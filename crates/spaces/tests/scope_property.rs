#![cfg(test)]

use std::collections::BTreeSet;

use kernel::SpaceId;
use proptest::prelude::*;
use spaces::{SpaceError, SpaceKind, Spaces};
use testkit::{InMemorySpaces, SequentialIds};

const COUNT: usize = 7;

#[derive(Debug, Clone, Copy)]
enum Step {
    Link(usize, usize),
    Unlink(usize, usize),
    Archive(usize),
    Reactivate(usize),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (0..COUNT, 0..COUNT).prop_map(|(a, b)| Step::Link(a, b)),
        2 => (0..COUNT, 0..COUNT).prop_map(|(a, b)| Step::Unlink(a, b)),
        1 => (0..COUNT).prop_map(Step::Archive),
        1 => (0..COUNT).prop_map(Step::Reactivate),
    ]
}

proptest! {
    #[test]
    fn escopo_so_contem_o_espaco_e_suas_ligacoes_diretas(steps in prop::collection::vec(step(), 0..60)) {
        let repository = InMemorySpaces::default();
        let ids = SequentialIds::default();
        let service = Spaces::new(&repository, &ids);
        let all: Vec<SpaceId> = (0..COUNT)
            .map(|index| service.create(SpaceKind::Study, &index.to_string()).expect("create").id)
            .collect();
        let mut links = BTreeSet::new();
        let mut archived = BTreeSet::new();

        for step in steps {
            match step {
                Step::Link(a, b) => {
                    if service.link(all[a], all[b]).is_ok() {
                        links.insert((a.min(b), a.max(b)));
                    }
                }
                Step::Unlink(a, b) => {
                    if service.unlink(all[a], all[b]).is_ok() {
                        links.remove(&(a.min(b), a.max(b)));
                    }
                }
                Step::Archive(a) => {
                    service.archive(all[a]).expect("archive");
                    archived.insert(a);
                }
                Step::Reactivate(a) => {
                    service.reactivate(all[a]).expect("reactivate");
                    archived.remove(&a);
                }
            }
        }

        for origin in 0..COUNT {
            let found = service.search_scope(all[origin]);
            if archived.contains(&origin) {
                prop_assert_eq!(found, Err(SpaceError::Archived));
                continue;
            }
            let expected: BTreeSet<SpaceId> = (0..COUNT)
                .filter(|&other| {
                    other == origin
                        || (links.contains(&(origin.min(other), origin.max(other))) && !archived.contains(&other))
                })
                .map(|index| all[index])
                .collect();
            let listed: Vec<SpaceId> = found.expect("scope").spaces().collect();
            prop_assert_eq!(listed.len(), expected.len());
            prop_assert_eq!(listed.into_iter().collect::<BTreeSet<_>>(), expected);
        }
    }
}
