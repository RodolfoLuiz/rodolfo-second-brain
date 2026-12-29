use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};

use classes::{
    Calendar, CalendarError, CalendarSource, ClassEvent, ClassRepository, ClassRepositoryError, ClassRule, Delta,
    Occurrence, SelectedCalendar, Window,
};
use kernel::{ClassId, SpaceId};

#[derive(Default)]
struct State {
    rules: Vec<ClassRule>,
    calendars: Vec<SelectedCalendar>,
    events: BTreeMap<ClassId, ClassEvent>,
    marked: BTreeMap<ClassId, SpaceId>,
}

#[derive(Default)]
pub struct InMemoryClasses {
    state: Mutex<State>,
}

impl State {
    fn read(&self, event: &ClassEvent) -> ClassEvent {
        ClassEvent {
            marked: self.marked.get(&event.id).copied(),
            ..event.clone()
        }
    }
}

impl InMemoryClasses {
    pub fn mark(&self, class: ClassId, study: SpaceId) {
        self.lock().marked.insert(class, study);
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ClassRepository for InMemoryClasses {
    fn rules(&self) -> Result<Vec<ClassRule>, ClassRepositoryError> {
        Ok(self.lock().rules.clone())
    }

    fn replace_rules(&self, rules: &[ClassRule]) -> Result<(), ClassRepositoryError> {
        self.lock().rules = rules.to_vec();
        Ok(())
    }

    fn calendars(&self) -> Result<Vec<SelectedCalendar>, ClassRepositoryError> {
        Ok(self.lock().calendars.clone())
    }

    fn replace_calendars(&self, calendars: &[SelectedCalendar]) -> Result<(), ClassRepositoryError> {
        self.lock().calendars = calendars.to_vec();
        Ok(())
    }

    fn event(&self, id: ClassId) -> Result<Option<ClassEvent>, ClassRepositoryError> {
        let state = self.lock();
        Ok(state.events.get(&id).map(|event| state.read(event)))
    }

    fn events(&self) -> Result<Vec<ClassEvent>, ClassRepositoryError> {
        let state = self.lock();
        Ok(state.events.values().map(|event| state.read(event)).collect())
    }

    fn apply(
        &self,
        saved: &[ClassEvent],
        deleted: &[ClassId],
        cursor: Option<&SelectedCalendar>,
    ) -> Result<(), ClassRepositoryError> {
        let mut state = self.lock();
        for event in saved {
            state.events.insert(event.id, event.clone());
        }
        for id in deleted {
            if !state.marked.contains_key(id) {
                state.events.remove(id);
            } else if let Some(event) = state.events.get_mut(id) {
                event.removed = true;
            }
        }
        if let Some(cursor) = cursor {
            for held in state.calendars.iter_mut().filter(|held| held.id == cursor.id) {
                held.clone_from(cursor);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub calendar: String,
    pub window: Window,
    pub cursor: Option<String>,
}

// Answers in the order they were scripted; with nothing scripted, nothing changed.
#[derive(Default)]
pub struct FakeCalendar {
    answers: Mutex<VecDeque<Result<Delta, CalendarError>>>,
    asked: Mutex<Vec<Asked>>,
    events: Mutex<BTreeMap<String, Result<Option<Occurrence>, CalendarError>>>,
    looked_up: Mutex<Vec<String>>,
}

impl FakeCalendar {
    pub fn answer(&self, answer: Result<Delta, CalendarError>) {
        self.answers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(answer);
    }

    // What a single lookup of this event answers; unknown events do not exist.
    pub fn knows(&self, event: &str, answer: Result<Option<Occurrence>, CalendarError>) {
        let mut events = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        events.insert(event.to_owned(), answer);
    }

    pub fn looked_up(&self) -> Vec<String> {
        self.looked_up.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl CalendarSource for FakeCalendar {
    fn calendars(&self) -> Result<Vec<Calendar>, CalendarError> {
        Ok(vec![Calendar {
            id: "aulas".to_owned(),
            name: "Aulas".to_owned(),
        }])
    }

    fn event(&self, _calendar: &str, event: &str) -> Result<Option<Occurrence>, CalendarError> {
        self.looked_up
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(event.to_owned());
        let events = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        events.get(event).cloned().unwrap_or(Ok(None))
    }

    fn changes(&self, calendar: &str, window: Window, cursor: Option<&str>) -> Result<Delta, CalendarError> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner).push(Asked {
            calendar: calendar.to_owned(),
            window,
            cursor: cursor.map(str::to_owned),
        });
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        answers.pop_front().unwrap_or_else(|| {
            Ok(Delta {
                cursor: cursor.map(str::to_owned),
                ..Delta::default()
            })
        })
    }
}
