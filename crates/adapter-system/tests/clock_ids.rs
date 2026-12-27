#![cfg(test)]

use std::sync::Arc;
use std::thread;

use adapter_system::{SystemClock, UuidV7Generator};
use kernel::{Clock, IdGenerator, UuidV7};
use testkit::FakeClock;
use time::macros::datetime;
use time::{Duration, OffsetDateTime, UtcOffset};

#[test]
fn o_relogio_do_sistema_da_a_hora_utc_e_o_fuso_local() {
    let before = OffsetDateTime::now_utc();

    let now = SystemClock.now_utc();

    assert!(now >= before && now - before < Duration::seconds(5));
    assert_eq!(now.offset(), UtcOffset::UTC);
    assert_eq!(
        SystemClock.local_offset(now),
        UtcOffset::local_offset_at(now).expect("offset")
    );
}

#[test]
fn ids_crescem_no_mesmo_milissegundo_e_com_o_relogio_atrasado() {
    let clock = Arc::new(FakeClock::new(datetime!(2026-03-10 12:00 UTC), UtcOffset::UTC));
    let generator = UuidV7Generator::new(clock.clone());
    let mut ids: Vec<UuidV7> = (0..1000).map(|_| generator.next_id()).collect();
    clock.advance(-Duration::hours(1));
    ids.extend((0..1000).map(|_| generator.next_id()));
    clock.advance(Duration::hours(2));
    ids.push(generator.next_id());

    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    for id in ids {
        assert_eq!(id.to_string().parse(), Ok(id));
    }
}

#[test]
fn ids_simultaneos_nao_se_repetem() {
    let generator = UuidV7Generator::new(Arc::new(SystemClock));
    let mut ids: Vec<UuidV7> = thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| (0..500).map(|_| generator.next_id()).collect::<Vec<_>>()))
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("join"))
            .collect()
    });

    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 4000);
}
