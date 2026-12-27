#![cfg(test)]

use std::collections::BTreeSet;

use backup::{BackupId, KEPT, expired, is_due, removable_blobs};
use kernel::{Sha256, UuidV7};
use proptest::collection::{btree_set, vec};
use proptest::option;
use proptest::prelude::*;
use testkit::FakeClock;
use time::macros::{datetime, offset};
use time::{Duration, OffsetDateTime};

fn id(n: u64) -> BackupId {
    BackupId::from(UuidV7::from_parts(n, [0; 10]))
}

fn sha(n: u8) -> Sha256 {
    Sha256::from_bytes([n; 32])
}

fn at(seconds: i64) -> OffsetDateTime {
    datetime!(2026-01-01 00:00 UTC) + Duration::seconds(seconds)
}

#[test]
fn backup_diario_so_vence_depois_de_24_horas() {
    let clock = FakeClock::new(at(0), offset!(-3));
    assert!(is_due(None, &clock));
    assert!(!is_due(Some(at(0)), &clock));
    clock.advance(Duration::hours(24));
    assert!(!is_due(Some(at(0)), &clock));
    clock.advance(Duration::seconds(1));
    assert!(is_due(Some(at(0)), &clock));
}

#[test]
fn data_no_futuro_nao_adia_o_backup_para_sempre() {
    let clock = FakeClock::new(at(0), offset!(UTC));
    assert!(is_due(Some(at(3600)), &clock));
}

proptest! {
    #[test]
    fn retencao_mantem_o_novo_e_os_mais_recentes(
        times in vec(0_i64..1000, 0..30),
        newest_time in 0_i64..1000,
    ) {
        let newest = id(0);
        let mut completed: Vec<_> = times.iter().enumerate().map(|(i, t)| (id(i as u64 + 1), at(*t))).collect();
        completed.push((newest, at(newest_time)));

        let gone: BTreeSet<_> = expired(&completed, newest).into_iter().collect();

        prop_assert!(!gone.contains(&newest));
        prop_assert_eq!(completed.len() - gone.len(), completed.len().min(KEPT));
        let others = completed.iter().filter(|(one, _)| *one != newest);
        type Dated = (BackupId, OffsetDateTime);
        let (removed, kept): (Vec<&Dated>, Vec<&Dated>) = others.partition(|(one, _)| gone.contains(one));
        for old in &removed {
            for stays in &kept {
                prop_assert!((old.1, old.0) < (stays.1, stays.0));
            }
        }
    }

    #[test]
    fn nenhum_blob_citado_por_backup_mantido_e_removido(
        stored in btree_set(0_u8..24, 0..24),
        kept in vec(option::weighted(0.9, btree_set(0_u8..24, 0..8)), 0..12),
    ) {
        let stored: BTreeSet<Sha256> = stored.into_iter().map(sha).collect();
        let kept: Vec<Option<BTreeSet<Sha256>>> =
            kept.into_iter().map(|one| one.map(|set| set.into_iter().map(sha).collect())).collect();
        let views: Vec<Option<&BTreeSet<Sha256>>> = kept.iter().map(Option::as_ref).collect();

        let removed = removable_blobs(&stored, &views);

        prop_assert!(removed.is_subset(&stored));
        for cited in kept.iter().flatten() {
            prop_assert!(removed.is_disjoint(cited));
        }
        if kept.iter().any(Option::is_none) {
            prop_assert!(removed.is_empty());
        } else {
            let cited: BTreeSet<Sha256> = kept.iter().flatten().flatten().copied().collect();
            prop_assert_eq!(removed, stored.difference(&cited).copied().collect());
        }
    }
}
