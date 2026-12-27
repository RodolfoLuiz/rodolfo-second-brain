#![cfg(test)]

use kernel::{Clock, Secret, SecretStore};
use testkit::{FakeClock, InMemorySecretStore};
use time::{Duration, OffsetDateTime, UtcOffset};

#[test]
fn segredo_nunca_aparece_em_debug() {
    let secret = Secret::new("token-sintetico-123".to_owned());
    let store = InMemorySecretStore::default();
    store.set("google", &secret).expect("set");

    assert_eq!(format!("{secret:?}"), "Secret(***)");
    assert!(!format!("{store:?}").contains("token-sintetico-123"));
    let read = store.get("google").expect("get").expect("stored");
    assert_eq!(read.expose(), "token-sintetico-123");
    assert!(!format!("{read:?}").contains("token"));
}

#[test]
fn cofre_falso_substitui_e_apaga() {
    let store = InMemorySecretStore::default();
    assert!(store.get("google").expect("get").is_none());

    store.set("google", &Secret::new("um".to_owned())).expect("set");
    store.set("google", &Secret::new("dois".to_owned())).expect("replace");
    assert_eq!(store.get("google").expect("get").expect("stored").expose(), "dois");

    store.delete("google").expect("delete");
    store.delete("google").expect("delete twice");
    assert!(store.get("google").expect("get").is_none());
}

#[test]
fn relogio_falso_avanca_e_informa_o_fuso_de_cada_instante() {
    let start = OffsetDateTime::from_unix_timestamp(1_800_000_000).expect("instant");
    let brasilia = UtcOffset::from_hms(-3, 0, 0).expect("offset");
    let paris = UtcOffset::from_hms(1, 0, 0).expect("offset");
    let clock = FakeClock::new(start, brasilia);

    assert_eq!(clock.now_utc(), start);
    clock.advance(Duration::hours(5));
    assert_eq!(clock.now_utc(), start + Duration::hours(5));
    assert_eq!(clock.local_offset(start), brasilia);
    clock.set_offset(paris);
    assert_eq!(clock.local_offset(start), paris);
}
