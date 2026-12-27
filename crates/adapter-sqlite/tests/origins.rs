#![cfg(test)]

use adapter_sqlite::Database;
use cards::Origins;
use kernel::SourceRef;
use rusqlite::Connection;

const ML: &str = "0190b8a4-7c2e-7f31-9a4b-000000000001";
const FRENCH: &str = "0190b8a4-7c2e-7f31-9a4b-000000000002";
const NOTE: &str = "0190b8a4-7c2e-7f31-9a4b-000000000011";
const TRASHED: &str = "0190b8a4-7c2e-7f31-9a4b-000000000012";

#[test]
fn origem_so_vale_no_proprio_estudo_e_fora_da_lixeira() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    let database = Database::open(&path).expect("open");
    let book = "a".repeat(64);
    Connection::open(&path)
        .expect("raw")
        .execute_batch(&format!(
            "INSERT INTO space VALUES ('{ML}', 'study', 'ML', 'ml', 0);
             INSERT INTO space VALUES ('{FRENCH}', 'study', 'Francês', 'francês', 0);
             INSERT INTO space_link VALUES ('{ML}', '{FRENCH}');
             INSERT INTO note VALUES ('{NOTE}', '{ML}', 't', 't', '', 'user', 0, 1, 1, NULL, 1);
             INSERT INTO note VALUES ('{TRASHED}', '{ML}', 'v', 'v', '', 'user', 0, 1, 1, 2, 1);
             INSERT INTO book VALUES ('{book}', 10, 't', '', NULL, NULL, NULL);
             INSERT INTO study_book VALUES ('{ML}', '{book}', 'a', NULL, 1);"
        ))
        .expect("seed");
    let origins = database.origins();
    let (ml, french) = (ML.parse().expect("id"), FRENCH.parse().expect("id"));
    let source = |text: String| -> SourceRef { text.parse().expect("source") };
    let cases = [
        (source(format!("note:{NOTE}")), true),
        (source(format!("note:{TRASHED}")), false),
        (source(format!("epub:{book}#epubcfi(/6/4)")), true),
        (source(format!("epub:{}#epubcfi(/6/4)", "b".repeat(64))), false),
        (source(format!("class:{NOTE}")), false),
        (source(format!("repo:{NOTE}")), false),
    ];

    for (case, expected) in cases {
        assert_eq!(origins.holds(ml, &case), Ok(expected), "{case}");
        assert_eq!(origins.holds(french, &case), Ok(false), "{case}");
    }
}
