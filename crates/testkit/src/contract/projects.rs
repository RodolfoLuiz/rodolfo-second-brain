use std::path::PathBuf;

use kernel::{IdGenerator, NoteId, RepoId, Sha256, SpaceId};
use projects::{Category, Placement, ProjectRepository, ProjectRepositoryError, Recorded, RepoLink};
use time::macros::datetime;

// The spaces and notes must already exist wherever the repository checks references to them.
pub fn run(repository: &dyn ProjectRepository, spaces: [SpaceId; 2], notes: [NoteId; 3], ids: &dyn IdGenerator) {
    let [one, other] = spaces;
    let [first, second, foreign] = notes;
    assert_eq!(repository.placement(first), Ok(None));

    let done = Placement {
        category: Category::Done,
        done_at: Some(datetime!(2026-03-10 12:00:00.123 UTC)),
        recorded: Some(Recorded {
            fingerprint: Sha256::from_bytes([7; 32]),
            at: datetime!(2026-03-11 8:00 UTC),
        }),
        ..Placement::new(one, first)
    };
    let pending = Placement {
        category: Category::Pending,
        ..Placement::new(one, second)
    };
    let elsewhere = Placement::new(other, foreign);
    assert_eq!(repository.save_placements(&[done, pending, elsewhere]), Ok(()));
    assert_eq!(repository.placement(first), Ok(Some(done)));
    let mut expected = vec![done, pending];
    expected.sort_by_key(|placement| placement.note);
    let found = repository.placements(one).map(|mut found| {
        found.sort_by_key(|placement| placement.note);
        found
    });
    assert_eq!(found, Ok(expected));

    let moved = Placement {
        category: Category::Architecture,
        done_at: None,
        recorded: None,
        ..done
    };
    assert_eq!(repository.save_placements(&[moved]), Ok(()));
    assert_eq!(repository.placement(first), Ok(Some(moved)));

    let link = |space, folder: Option<&str>, remote: Option<&str>| RepoLink {
        id: RepoId::from(ids.next_id()),
        space,
        folder: folder.map(PathBuf::from),
        remote: remote.map(str::to_owned),
    };
    let local = link(one, Some("C:\\exemplo\\um"), None);
    let remote = link(one, None, Some("https://example.org/dois.git"));
    let theirs = link(other, Some("C:\\exemplo\\um"), Some("git@example.org:um.git"));
    for entry in [&local, &remote, &theirs] {
        assert_eq!(repository.insert_repo(entry), Ok(()));
    }
    assert_eq!(repository.insert_repo(&local), Err(ProjectRepositoryError::DuplicateId));
    assert_eq!(repository.repo(remote.id), Ok(Some(remote.clone())));
    assert_eq!(repository.repos(one), Ok(vec![local.clone(), remote.clone()]));
    let all = repository.all_repos().map(|mut all| {
        all.sort_by_key(|entry| entry.id);
        all
    });
    assert_eq!(all, Ok(vec![local.clone(), remote.clone(), theirs.clone()]));
    assert_eq!(repository.delete_repo(local.id), Ok(()));
    assert_eq!(repository.delete_repo(local.id), Err(ProjectRepositoryError::NotFound));
    assert_eq!(repository.repos(one), Ok(vec![remote]));
    assert_eq!(repository.repos(other), Ok(vec![theirs]));
}
