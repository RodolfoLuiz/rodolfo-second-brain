#![cfg(test)]

use std::sync::Arc;

use app::ReadingStudies;
use reading::{SpaceState, StudySpaces, StudySpacesError};
use spaces::{SpaceKind, Spaces};
use testkit::{InMemorySpaces, SequentialIds};

#[test]
fn only_an_active_study_takes_books_and_marks() {
    let repository = Arc::new(InMemorySpaces::default());
    let ids = SequentialIds::default();
    let spaces = Spaces::new(repository.as_ref(), &ids);
    let create = |kind, name| spaces.create(kind, name).expect("space").id;
    let study = create(SpaceKind::Study, "ML");
    let project = create(SpaceKind::Project, "Pipeline");
    let studies = ReadingStudies(repository.clone());
    assert_eq!(studies.state(study), Ok(SpaceState::ActiveStudy));
    assert_eq!(studies.state(project), Ok(SpaceState::NotStudy));
    spaces.archive(study).expect("archived");
    assert_eq!(studies.state(study), Ok(SpaceState::ArchivedStudy));
    assert_eq!(
        studies.state("01920000-0000-7000-8000-00000000ffff".parse().expect("id")),
        Err(StudySpacesError::NotFound)
    );
}
