use std::collections::BTreeSet;

use kernel::Sha256;
use time::OffsetDateTime;

use crate::BackupId;

pub const KEPT: usize = 10;

pub fn expired(completed: &[(BackupId, OffsetDateTime)], newest: BackupId) -> Vec<BackupId> {
    // The one just finished stays even if the clock ran backwards.
    let mut others: Vec<_> = completed.iter().filter(|(id, _)| *id != newest).collect();
    others.sort_by_key(|(id, at)| std::cmp::Reverse((*at, *id)));
    others.into_iter().skip(KEPT - 1).map(|(id, _)| *id).collect()
}

pub fn removable_blobs(stored: &BTreeSet<Sha256>, kept: &[Option<&BTreeSet<Sha256>>]) -> BTreeSet<Sha256> {
    let Some(cited) = kept.iter().copied().collect::<Option<Vec<_>>>() else {
        return BTreeSet::new();
    };
    stored
        .iter()
        .filter(|hash| !cited.iter().any(|one| one.contains(hash)))
        .copied()
        .collect()
}
