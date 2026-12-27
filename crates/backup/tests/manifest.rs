#![cfg(test)]

use backup::{FORMAT_VERSION, FileEntry, Manifest, ManifestError, digest};
use kernel::Sha256;
use serde_json::{Value, json};
use time::macros::datetime;

fn hash(text: &str) -> Sha256 {
    digest(&text.as_bytes().to_vec()).expect("digest")
}

fn manifest() -> Manifest {
    Manifest {
        app_version: "0.1.0".to_owned(),
        schema_version: 4,
        created_at: datetime!(2026-03-10 12:34:56.789 UTC),
        database: FileEntry {
            sha256: hash("banco"),
            size: 4096,
        },
        blobs: vec![FileEntry {
            sha256: hash("livro"),
            size: 7,
        }],
    }
}

fn value() -> Value {
    serde_json::from_slice(&manifest().encode()).expect("json")
}

fn reseal(mut value: Value) -> Vec<u8> {
    let object = value.as_object_mut().expect("object");
    object.remove("checksum");
    let sum = hash(&serde_json::to_string(&value).expect("canonical")).to_string();
    value["checksum"] = Value::String(sum);
    serde_json::to_vec(&value).expect("json")
}

fn altered(change: impl FnOnce(&mut Value)) -> Result<Manifest, ManifestError> {
    let mut value = value();
    change(&mut value);
    Manifest::decode(&reseal(value))
}

#[test]
fn ida_e_volta_legivel_e_estavel() {
    let bytes = manifest().encode();
    let text = String::from_utf8(bytes.clone()).expect("utf-8");

    assert_eq!(Manifest::decode(&bytes), Ok(manifest()));
    assert_eq!(manifest().encode(), bytes);
    assert!(
        text.contains("\n  \"format\": \"rodolfo-second-brain-backup\""),
        "{text}"
    );
    assert!(text.contains("\"format_version\": 1"));
    assert!(text.contains("\"app_version\": \"0.1.0\""));
    assert!(text.contains("\"schema_version\": 4"));
    assert!(text.contains("\"created_at\": \"2026-03-10T12:34:56.789Z\""));
    assert!(text.contains(&hash("livro").to_string()));
}

#[test]
fn campo_desconhecido_e_tolerado() {
    let found = altered(|value| {
        value["futuro"] = json!({"a": [1, 2]});
        value["database"]["extra"] = json!("x");
        value["blobs"][0]["extra"] = json!(true);
    });

    assert_eq!(found, Ok(manifest()));
}

#[test]
fn formato_mais_novo_e_recusado_com_explicacao_mesmo_que_mude_tudo() {
    let newer = FORMAT_VERSION + 1;
    let bytes = serde_json::to_vec(&json!({"format": "rodolfo-second-brain-backup", "format_version": newer}));

    let error = Manifest::decode(&bytes.expect("json")).expect_err("newer");

    assert_eq!(
        error,
        ManifestError::NewerFormat {
            found: u64::from(newer)
        }
    );
    assert!(error.to_string().contains("atualize o app"), "{error}");
}

#[test]
fn alteracao_sem_recalcular_a_soma_e_recusada() {
    for (field, change) in [
        ("app_version", json!("0.1.1")),
        ("created_at", json!("2026-03-10T12:34:56.788Z")),
        ("schema_version", json!(3)),
    ] {
        let mut value = value();
        value[field] = change;
        let bytes = serde_json::to_vec(&value).expect("json");
        assert_eq!(Manifest::decode(&bytes), Err(ManifestError::Checksum), "{field}");
    }
}

#[test]
fn valores_invalidos_sao_recusados() {
    let blob = value()["blobs"][0].clone();
    let upper = hash("livro").to_string().to_uppercase();
    let cases: Vec<(&str, Value)> = vec![
        ("/format", json!("outro")),
        ("/format_version", json!(0)),
        ("/format_version", json!("1")),
        ("/app_version", json!("")),
        ("/app_version", json!("a\u{0}b")),
        ("/app_version", json!("v".repeat(65))),
        ("/schema_version", json!(0)),
        ("/schema_version", json!(-1)),
        ("/schema_version", json!(5_000_000_000_u64)),
        ("/created_at", json!("ontem")),
        ("/database/size", json!(0)),
        ("/database/size", json!(-1)),
        ("/database/size", json!(u64::MAX)),
        ("/database/sha256", json!("abc")),
        ("/database", json!(null)),
        ("/blobs", json!({})),
        ("/blobs/0/sha256", json!("../../brain.db")),
        ("/blobs/0/sha256", json!(upper)),
        ("/blobs/0/size", json!(u64::MAX)),
        ("/blobs", json!([blob, blob])),
    ];
    for (pointer, bad) in cases {
        let found = altered(|value| *value.pointer_mut(pointer).expect(pointer) = bad.clone());
        assert!(
            matches!(found, Err(ManifestError::Invalid(_))),
            "{pointer} {bad}: {found:?}"
        );
    }
}

#[test]
fn lixo_e_tamanho_excessivo_sao_recusados() {
    for bytes in [&b""[..], b"{", b"[]", b"null", &[0xff, 0xfe]] {
        assert_eq!(Manifest::decode(bytes), Err(ManifestError::Malformed));
    }
    let huge = vec![b' '; 32 * 1024 * 1024 + 1];
    assert_eq!(Manifest::decode(&huge), Err(ManifestError::TooLarge));
}
