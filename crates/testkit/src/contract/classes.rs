use classes::{ClassEvent, ClassNote, ClassRepository, ClassRule, EventKey, SelectedCalendar};
use kernel::{ClassId, IdGenerator, NoteId, SpaceId};
use time::macros::datetime;

// The study and the note must already exist wherever the repository checks references to them.
pub fn run(repository: &dyn ClassRepository, study: SpaceId, note: NoteId, ids: &dyn IdGenerator) {
    let rule = ClassRule {
        study,
        prefix: "ML".to_owned(),
    };
    assert_eq!(repository.replace_rules(std::slice::from_ref(&rule)), Ok(()));
    assert_eq!(repository.rules(), Ok(vec![rule]));
    let calendar = SelectedCalendar {
        id: "aulas".to_owned(),
        cursor: None,
        until: None,
    };
    assert_eq!(repository.replace_calendars(std::slice::from_ref(&calendar)), Ok(()));

    let event = |name: &str| ClassEvent {
        id: ClassId::from(ids.next_id()),
        key: EventKey {
            calendar: "aulas".to_owned(),
            event: name.to_owned(),
        },
        title: "ML T1".to_owned(),
        start: datetime!(2026-03-10 13:00 UTC),
        end: datetime!(2026-03-10 14:00 UTC),
        all_day: false,
        removed: false,
        chosen: None,
        note: None,
        reserved: None,
        marked: None,
    };
    let first = ClassEvent {
        chosen: Some(study),
        note: Some(ClassNote { note, study }),
        removed: true,
        reserved: Some(ClassNote { note, study }),
        ..event("um")
    };
    let second = event("dois");
    let cursor = SelectedCalendar {
        cursor: Some("c1".to_owned()),
        until: Some(datetime!(2026-06-08 13:00 UTC)),
        ..calendar
    };
    let saved = [first.clone(), second.clone()];
    assert_eq!(repository.apply(&saved, &[], Some(&cursor)), Ok(()));
    assert_eq!(repository.calendars(), Ok(vec![cursor.clone()]));
    assert_eq!(repository.event(first.id), Ok(Some(first.clone())));
    assert_eq!(repository.event(second.id), Ok(Some(second.clone())));
    let moved = ClassEvent {
        start: datetime!(2026-03-11 13:00 UTC),
        ..first.clone()
    };
    assert_eq!(
        repository.apply(std::slice::from_ref(&moved), &[second.id], None),
        Ok(())
    );
    assert_eq!(repository.events(), Ok(vec![moved]));
    assert_eq!(repository.calendars(), Ok(vec![cursor]));
}
