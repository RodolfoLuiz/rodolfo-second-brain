use std::collections::{BTreeMap, BTreeSet};

use kernel::{ClassId, Clock, IdGenerator, NoteId, SpaceId};
use time::Duration;

use crate::{
    Assignment, CalendarError, CalendarSource, ClassEvent, ClassNote, ClassNotes, ClassRepository,
    ClassRepositoryError, ClassRule, ClassStudies, ClassView, Delta, EventKey, Lookup, NoteState, Occurrence,
    SelectedCalendar, StudyState, Window,
};

pub const DAYS_BEHIND: i64 = 30;
pub const DAYS_AHEAD: i64 = 90;
// The window is read again from the start before it gets this close to its end.
pub const DAYS_AHEAD_AT_LEAST: i64 = 60;
// The limit of a note title.
const TITLE_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClassError {
    #[error("aula não encontrada")]
    NotFound,
    #[error("estudo não encontrado")]
    StudyNotFound,
    #[error("o espaço não é um estudo")]
    NotAStudy,
    #[error("o estudo está arquivado; reative-o para continuar")]
    Archived,
    #[error("a regra não pode ficar vazia")]
    EmptyRule,
    #[error("essa regra já existe neste estudo")]
    RepeatedRule,
    #[error("a aula não corresponde às regras de nenhum estudo")]
    Unmatched,
    #[error("a aula corresponde a mais de um estudo; escolha um")]
    ChooseStudy(Vec<SpaceId>),
    #[error("a nota desta aula está na lixeira; recupere-a ou espere o prazo terminar")]
    NoteTrashed,
    #[error("{0}")]
    Calendar(#[from] CalendarError),
    #[error("{0}")]
    Lookup(#[from] Lookup),
    #[error("{0}")]
    Repository(#[from] ClassRepositoryError),
}

#[derive(Clone, Copy)]
pub struct Ports<'a> {
    pub repository: &'a dyn ClassRepository,
    pub studies: &'a dyn ClassStudies,
    pub notes: &'a dyn ClassNotes,
    pub clock: &'a dyn Clock,
    pub ids: &'a dyn IdGenerator,
}

#[derive(Clone, Copy)]
pub struct Classes<'a> {
    ports: Ports<'a>,
}

impl<'a> Classes<'a> {
    pub fn new(ports: Ports<'a>) -> Self {
        Self { ports }
    }

    pub fn add_rule(&self, study: SpaceId, prefix: &str) -> Result<(), ClassError> {
        self.active(study)?;
        let prefix = prefix.trim();
        if prefix.is_empty() {
            return Err(ClassError::EmptyRule);
        }
        let mut rules = self.ports.repository.rules()?;
        if rules
            .iter()
            .any(|rule| rule.study == study && same(&rule.prefix, prefix))
        {
            return Err(ClassError::RepeatedRule);
        }
        rules.push(ClassRule {
            study,
            prefix: prefix.to_owned(),
        });
        Ok(self.ports.repository.replace_rules(&rules)?)
    }

    pub fn remove_rule(&self, study: SpaceId, prefix: &str) -> Result<(), ClassError> {
        let mut rules = self.ports.repository.rules()?;
        rules.retain(|rule| rule.study != study || !same(&rule.prefix, prefix.trim()));
        Ok(self.ports.repository.replace_rules(&rules)?)
    }

    pub fn rules(&self, study: SpaceId) -> Result<Vec<ClassRule>, ClassError> {
        let mut rules = self.ports.repository.rules()?;
        rules.retain(|rule| rule.study == study);
        Ok(rules)
    }

    // Classes with a note outlive the choice of their calendar.
    pub fn select_calendars(&self, ids: &[&str]) -> Result<(), ClassError> {
        let held = self.ports.repository.calendars()?;
        let selected: Vec<SelectedCalendar> = ids
            .iter()
            .map(|&id| {
                let kept = held.iter().find(|calendar| calendar.id == id);
                kept.cloned().unwrap_or_else(|| SelectedCalendar {
                    id: id.to_owned(),
                    cursor: None,
                    until: None,
                })
            })
            .collect();
        let dropped: Vec<ClassId> = self
            .ports
            .repository
            .events()?
            .into_iter()
            .filter(|event| !noted(event) && !ids.contains(&event.key.calendar.as_str()))
            .map(|event| event.id)
            .collect();
        self.ports.repository.apply(&[], &dropped, None)?;
        Ok(self.ports.repository.replace_calendars(&selected)?)
    }

    // A calendar that fails leaves everything known about it as it was.
    pub fn refresh(&self, source: &dyn CalendarSource) -> Result<(), ClassError> {
        let now = self.ports.clock.now_utc();
        let window = Window {
            from: now - Duration::days(DAYS_BEHIND),
            until: now + Duration::days(DAYS_AHEAD),
        };
        for calendar in self.ports.repository.calendars()? {
            let ahead = now + Duration::days(DAYS_AHEAD_AT_LEAST);
            let cursor = calendar
                .cursor
                .as_deref()
                .filter(|_| calendar.until.is_some_and(|until| until >= ahead));
            let (delta, complete) = match source.changes(&calendar.id, window, cursor) {
                Err(CalendarError::CursorExpired) if cursor.is_some() => {
                    (source.changes(&calendar.id, window, None)?, true)
                }
                answer => (answer?, cursor.is_none()),
            };
            let read = SelectedCalendar {
                until: if complete { Some(window.until) } else { calendar.until },
                cursor: delta.cursor.clone(),
                id: calendar.id,
            };
            self.merge(source, window, delta, complete, &read)?;
        }
        Ok(())
    }

    // The classes of the study and the ones it disputes, in the order they happen.
    pub fn list(&self, study: SpaceId) -> Result<Vec<ClassView>, ClassError> {
        let rules = self.active_rules()?;
        let mut views: Vec<ClassView> = self
            .ports
            .repository
            .events()?
            .into_iter()
            .filter_map(|event| {
                let assignment = assignment(&event, &rules)?;
                let here = match &assignment {
                    Assignment::Study(one) => *one == study,
                    Assignment::Conflict(all) => all.contains(&study),
                };
                here.then_some(ClassView { event, assignment })
            })
            .collect();
        views.sort_by(|one, other| (one.event.start, &one.event.key).cmp(&(other.event.start, &other.event.key)));
        Ok(views)
    }

    pub fn choose(&self, class: ClassId, study: SpaceId) -> Result<(), ClassError> {
        let event = self.event(class)?;
        if !matching(&event, &self.active_rules()?).contains(&study) {
            return Err(ClassError::Unmatched);
        }
        let chosen = ClassEvent {
            chosen: Some(study),
            ..event
        };
        Ok(self.ports.repository.apply(&[chosen], &[], None)?)
    }

    // The note of the class, created on the first request.
    pub fn open_note(&self, class: ClassId) -> Result<NoteId, ClassError> {
        let event = self.event(class)?;
        for held in [event.note, event.reserved].into_iter().flatten() {
            let state = self.ports.notes.state(held.note)?;
            if state == NoteState::Gone {
                continue;
            }
            if event.note != Some(held) {
                self.link(event, held)?;
            }
            return match state {
                NoteState::Trashed => Err(ClassError::NoteTrashed),
                _ => Ok(held.note),
            };
        }
        let study = match assignment(&event, &self.active_rules()?) {
            None => return Err(ClassError::Unmatched),
            Some(Assignment::Conflict(all)) => return Err(ClassError::ChooseStudy(all)),
            Some(Assignment::Study(study)) => study,
        };
        self.active(study)?;
        let note = match event.reserved {
            Some(reserved) => reserved.note,
            None => NoteId::from(self.ports.ids.next_id()),
        };
        let held = ClassNote { note, study };
        let reserved = ClassEvent {
            reserved: Some(held),
            ..event
        };
        self.ports
            .repository
            .apply(std::slice::from_ref(&reserved), &[], None)?;
        self.ports.notes.create(note, study, &self.note_title(&reserved))?;
        self.link(reserved, held)?;
        Ok(note)
    }

    fn link(&self, event: ClassEvent, held: ClassNote) -> Result<(), ClassError> {
        let linked = ClassEvent {
            note: Some(held),
            reserved: None,
            ..event
        };
        Ok(self.ports.repository.apply(&[linked], &[], None)?)
    }

    fn merge(
        &self,
        source: &dyn CalendarSource,
        window: Window,
        delta: Delta,
        complete: bool,
        read: &SelectedCalendar,
    ) -> Result<(), ClassError> {
        let mut held: BTreeMap<String, ClassEvent> = self
            .ports
            .repository
            .events()?
            .into_iter()
            .filter(|event| event.key.calendar == read.id)
            .map(|event| (event.key.event.clone(), event))
            .collect();
        let mut saved = Vec::new();
        for occurrence in delta.changed {
            let event = held.remove(&occurrence.event).unwrap_or_else(|| ClassEvent {
                id: ClassId::from(self.ports.ids.next_id()),
                key: EventKey {
                    calendar: read.id.clone(),
                    event: occurrence.event.clone(),
                },
                title: String::new(),
                start: occurrence.start,
                end: occurrence.end,
                all_day: false,
                removed: false,
                chosen: None,
                note: None,
                reserved: None,
            });
            saved.push(updated(event, occurrence));
        }
        let mut deleted = Vec::new();
        for event in held.into_values() {
            let cancelled = delta.removed.contains(&event.key.event);
            let unlisted = complete && event.start < window.until && event.end > window.from;
            if !cancelled && !unlisted {
                continue;
            }
            if !noted(&event) {
                deleted.push(event.id);
            } else if cancelled {
                saved.push(ClassEvent { removed: true, ..event });
            } else if !event.removed {
                // It may only have moved out of the window; a failed question changes nothing.
                match source.event(&read.id, &event.key.event) {
                    Ok(Some(occurrence)) => saved.push(updated(event, occurrence)),
                    Ok(None) => saved.push(ClassEvent { removed: true, ..event }),
                    Err(_) => {}
                }
            }
        }
        Ok(self.ports.repository.apply(&saved, &deleted, Some(read))?)
    }

    fn note_title(&self, event: &ClassEvent) -> String {
        let start = if event.all_day {
            event.start
        } else {
            event.start.to_offset(self.ports.clock.local_offset(event.start))
        };
        let date = format!(" ({:02}/{:02}/{})", start.day(), u8::from(start.month()), start.year());
        let plain: String = event
            .title
            .chars()
            .map(|c| if c.is_control() || "[]|".contains(c) { ' ' } else { c })
            .collect();
        let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
        let room = TITLE_CHARS - date.chars().count();
        let plain: String = plain.chars().take(room).collect();
        format!("{}{date}", plain.trim_end())
    }

    fn event(&self, class: ClassId) -> Result<ClassEvent, ClassError> {
        self.ports.repository.event(class)?.ok_or(ClassError::NotFound)
    }

    fn active(&self, study: SpaceId) -> Result<(), ClassError> {
        match self.ports.studies.state(study)? {
            StudyState::Active => Ok(()),
            StudyState::Archived => Err(ClassError::Archived),
            StudyState::NotStudy => Err(ClassError::NotAStudy),
            StudyState::Missing => Err(ClassError::StudyNotFound),
        }
    }

    fn active_rules(&self) -> Result<Vec<ClassRule>, ClassError> {
        let mut active = Vec::new();
        for rule in self.ports.repository.rules()? {
            if self.ports.studies.state(rule.study)? == StudyState::Active {
                active.push(rule);
            }
        }
        Ok(active)
    }
}

fn noted(event: &ClassEvent) -> bool {
    event.note.is_some() || event.reserved.is_some()
}

fn updated(event: ClassEvent, occurrence: Occurrence) -> ClassEvent {
    ClassEvent {
        title: occurrence.title,
        start: occurrence.start,
        end: occurrence.end,
        all_day: occurrence.all_day,
        removed: false,
        ..event
    }
}

fn same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

fn matching(event: &ClassEvent, rules: &[ClassRule]) -> Vec<SpaceId> {
    let studies = rules.iter().filter(|rule| rule.matches(&event.title));
    let studies: BTreeSet<SpaceId> = studies.map(|rule| rule.study).collect();
    studies.into_iter().collect()
}

// A note ties the class to its study, whatever the rules or the title become.
fn assignment(event: &ClassEvent, rules: &[ClassRule]) -> Option<Assignment> {
    if let Some(held) = event.note {
        return Some(Assignment::Study(held.study));
    }
    let matching = matching(event, rules);
    if let Some(chosen) = event.chosen.filter(|chosen| matching.contains(chosen)) {
        return Some(Assignment::Study(chosen));
    }
    match matching.as_slice() {
        [] => None,
        [one] => Some(Assignment::Study(*one)),
        _ => Some(Assignment::Conflict(matching)),
    }
}
