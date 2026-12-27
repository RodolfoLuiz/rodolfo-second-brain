#![cfg(test)]

use adapter_sqlite::{Database, Owner};
use cards::CardImages;
use kernel::{Sha256, SpaceId};
use rusqlite::Connection;
use tempfile::TempDir;

const ML: &str = "0190b8a4-7c2e-7f31-9a4b-000000000001";
const OTHER: &str = "0190b8a4-7c2e-7f31-9a4b-000000000002";
const NOTE: &str = "0190b8a4-7c2e-7f31-9a4b-000000000011";
const FOREIGN_NOTE: &str = "0190b8a4-7c2e-7f31-9a4b-000000000012";
const CARD: &str = "0190b8a4-7c2e-7f31-9a4b-000000000021";
const COPY: &str = "0190b8a4-7c2e-7f31-9a4b-000000000022";
const BEFORE_007: [&str; 6] = [
    include_str!("../migrations/001_foundation.sql"),
    include_str!("../migrations/002_reading.sql"),
    include_str!("../migrations/003_cards.sql"),
    include_str!("../migrations/004_backup.sql"),
    include_str!("../migrations/005_sync.sql"),
    include_str!("../migrations/006_brain.sql"),
];

fn hash(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

fn owned(space: &str, note: &str, attachment: u8, image: u8) -> String {
    format!(
        "INSERT INTO attachment VALUES
             ('0190b8a4-7c2e-7f31-9a4b-{attachment:012}', '{space}', '{note}', '{}', 'image/png', 'f.png', 1);",
        hash(image)
    )
}

fn seed() -> String {
    let note = |id: &str, space: &str| {
        format!("INSERT INTO note VALUES ('{id}', '{space}', 't', 't', 'texto', 'user', 0, 1, 1, NULL, 1);")
    };
    [
        format!("INSERT INTO space VALUES ('{ML}', 'study', 'ML', 'ml', 0);"),
        format!("INSERT INTO space VALUES ('{OTHER}', 'study', 'RL', 'rl', 0);"),
        note(NOTE, ML),
        note(FOREIGN_NOTE, OTHER),
        owned(ML, NOTE, 31, 1),
        owned(ML, NOTE, 32, 2),
        owned(OTHER, FOREIGN_NOTE, 33, 9),
    ]
    .concat()
}

fn image(n: u8) -> String {
    format!("![i](attachment:{})", hash(n))
}

fn card(id: &str, front: &str, back: &str) -> String {
    format!("INSERT INTO card VALUES ('{id}', '{ML}', 'basic', '{front}', '{back}', NULL, 0, 1, 1, NULL, 1);")
}

struct World {
    database: Database,
    raw: Connection,
    _dir: TempDir,
}

fn world(before: &str) -> World {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    if !before.is_empty() {
        let old = Connection::open(&path).expect("old");
        for migration in BEFORE_007 {
            old.execute_batch(migration).expect("migration");
        }
        old.execute_batch(&format!("PRAGMA user_version = 6; {before}"))
            .expect("old data");
    }
    let database = Database::open(&path).expect("open");
    let raw = Connection::open(&path).expect("raw");
    raw.pragma_update(None, "foreign_keys", true).expect("fk");
    World {
        _dir: dir,
        database,
        raw,
    }
}

impl World {
    fn run(&self, sql: &str) {
        self.raw.execute_batch(sql).expect(sql);
    }

    fn rows(&self) -> Vec<(String, u8)> {
        let sql = "SELECT card_id, sha256 FROM card_image ORDER BY card_id, sha256";
        let mut statement = self.raw.prepare(sql).expect("prepare");
        let rows = statement.query_map([], |row| {
            let digits: String = row.get(1)?;
            Ok((row.get(0)?, u8::from_str_radix(&digits[..2], 16).expect("hex")))
        });
        rows.expect("query").map(|row| row.expect("row")).collect()
    }

    fn owners(&self, images: &[u8]) -> Vec<Owner> {
        let hashes: Vec<Sha256> = images.iter().map(|n| hash(*n).parse().expect("hash")).collect();
        let owners = self.database.blob_owners(&hashes).expect("owners");
        owners.into_iter().map(|(_, owner)| owner).collect()
    }

    fn holds(&self, space: &str, image: u8) -> bool {
        let space: SpaceId = space.parse().expect("space");
        let image: Sha256 = hash(image).parse().expect("hash");
        self.database.cards().holds_image(space, image).expect("holds")
    }
}

fn of(card: &str, images: &[u8]) -> Vec<(String, u8)> {
    images.iter().map(|image| (card.to_owned(), *image)).collect()
}

#[test]
fn a_migracao_liga_os_cards_existentes_as_imagens_das_notas_do_mesmo_espaco() {
    let front = format!("{} {}", image(1), image(9));
    let mut before = seed();
    before.push_str(&card(CARD, &front, &image(2)));
    before.push_str(&format!(
        "INSERT INTO card VALUES ('{COPY}', '{ML}', 'basic', '{}', 'r', NULL, 0, 1, 1, 2, 2);",
        image(1)
    ));

    let world = world(&before);

    assert_eq!(world.rows(), of(CARD, &[1, 2]));
    assert!(world.holds(ML, 1) && world.holds(ML, 2));
    assert!(!world.holds(ML, 9) && !world.holds(OTHER, 1) && !world.holds(OTHER, 9));
}

#[test]
fn criar_editar_e_excluir_o_card_mantem_as_imagens_dele() {
    let world = world("");
    world.run(&seed());
    world.run(&card(CARD, &format!("{} {}", image(1), image(9)), "r"));
    assert_eq!(world.rows(), of(CARD, &[1]));

    world.run("DELETE FROM note");
    assert_eq!(world.rows(), of(CARD, &[1]), "the image outlives the note");

    world.run(&card(COPY, "p", &image(1)));
    world.run(&format!("UPDATE card SET back = '{}' WHERE id = '{CARD}'", image(2)));
    assert_eq!(
        world.rows(),
        [of(CARD, &[1]), of(COPY, &[1])].concat(),
        "an image nobody owns does not enter"
    );

    world.run(&format!("UPDATE card SET front = 'sem figura' WHERE id = '{CARD}'"));
    assert_eq!(world.rows(), of(COPY, &[1]));

    world.run(&format!("UPDATE card SET deleted_at = 5 WHERE id = '{COPY}'"));
    assert_eq!(world.rows(), []);
    assert!(!world.holds(ML, 1));
}

#[test]
fn uma_alteracao_recusada_nao_muda_as_imagens() {
    let world = world("");
    world.run(&seed());
    world.run(&card(CARD, &image(1), "r"));

    world.run(&format!(
        "BEGIN; UPDATE card SET front = '{}' WHERE id = '{CARD}'; ROLLBACK;",
        image(2)
    ));

    assert_eq!(world.rows(), of(CARD, &[1]));
}

const DRAFT: &str = "0190b8a4-7c2e-7f31-9a4b-000000000041";
const OTHER_DRAFT: &str = "0190b8a4-7c2e-7f31-9a4b-000000000042";

fn draft(id: &str, state: &str, front: &str) -> String {
    format!(
        "INSERT INTO card_draft (id, space_id, state, kind, front, back, proposed_kind, proposed_front,
             proposed_back, source, created_at, updated_at, revision)
         VALUES ('{id}', '{ML}', '{state}', 'basic', '{front}', 'r', 'basic', 'p', 'r', 'note:{NOTE}', 1, 1, 1);"
    )
}

impl World {
    fn drafted(&self) -> Vec<(String, u8)> {
        let sql = "SELECT draft_id, sha256 FROM draft_image ORDER BY draft_id, sha256";
        let mut statement = self.raw.prepare(sql).expect("prepare");
        let rows = statement.query_map([], |row| {
            let digits: String = row.get(1)?;
            Ok((row.get(0)?, u8::from_str_radix(&digits[..2], 16).expect("hex")))
        });
        rows.expect("query").map(|row| row.expect("row")).collect()
    }
}

#[test]
fn o_rascunho_pendente_segura_a_imagem_ate_ser_decidido_ou_apagado() {
    let world = world("");
    world.run(&seed());
    world.run(&draft(DRAFT, "proposed", &format!("{} {}", image(1), image(9))));
    assert_eq!(world.drafted(), of(DRAFT, &[1]));

    world.run("DELETE FROM note");
    assert!(world.holds(ML, 1) && !world.holds(OTHER, 1) && !world.holds(ML, 9));

    world.run(&draft(OTHER_DRAFT, "proposed", &image(1)));
    world.run(&card(COPY, "p", &image(1)));
    assert_eq!(world.drafted(), [of(DRAFT, &[1]), of(OTHER_DRAFT, &[1])].concat());
    assert_eq!(world.rows(), of(COPY, &[1]), "a card may take what only a draft holds");

    world.run(&format!("UPDATE card SET deleted_at = 5 WHERE id = '{COPY}'"));
    world.run(&format!(
        "UPDATE card_draft SET state = 'edited', front = 'x {}' WHERE id = '{DRAFT}'",
        image(1)
    ));
    assert_eq!(world.drafted(), [of(DRAFT, &[1]), of(OTHER_DRAFT, &[1])].concat());

    world.run(&format!(
        "UPDATE card_draft SET state = 'discarded' WHERE id = '{DRAFT}'"
    ));
    assert_eq!(world.drafted(), of(OTHER_DRAFT, &[1]));
    world.run(&format!("DELETE FROM card_draft WHERE id = '{OTHER_DRAFT}'"));
    assert_eq!(world.drafted(), []);
    assert!(!world.holds(ML, 1));
}

#[test]
fn aprovar_passa_a_imagem_do_rascunho_ao_card() {
    let world = world("");
    world.run(&seed());
    world.run(&draft(DRAFT, "proposed", &image(1)));
    world.run("DELETE FROM note");

    world.run("BEGIN");
    world.run(&card(CARD, &image(1), "r"));
    world.run(&format!(
        "UPDATE card_draft SET state = 'approved', card_id = '{CARD}' WHERE id = '{DRAFT}'; COMMIT;"
    ));

    assert_eq!(world.rows(), of(CARD, &[1]));
    assert_eq!(world.drafted(), []);
}

#[test]
fn a_migracao_liga_os_rascunhos_pendentes_as_imagens_das_notas() {
    let mut before = seed();
    before.push_str(&draft(DRAFT, "proposed", &format!("{} {}", image(1), image(9))));
    before.push_str(&draft(OTHER_DRAFT, "proposed", &image(2)));
    before.push_str(&format!(
        "UPDATE card_draft SET state = 'discarded' WHERE id = '{OTHER_DRAFT}';"
    ));

    let world = world(&before);

    assert_eq!(world.drafted(), of(DRAFT, &[1]));
}

#[test]
fn o_dono_de_uma_imagem_segura_so_por_card_ou_rascunho_e_o_estudo_com_um_resumo() {
    let world = world("");
    world.run(&seed());
    let long = "Qual é a função de ativação mais usada em redes profundas hoje em dia?";
    world.run(&card(CARD, &format!("{long}\n\n{}", image(1)), "r"));
    world.run(&draft(
        DRAFT,
        "proposed",
        &format!("Veja ![a curva](attachment:{})", hash(2)),
    ));
    world.run("DELETE FROM note");

    let owners = world.owners(&[1, 2]);

    assert_eq!(
        owners,
        [
            Owner::Card {
                study: "ML".to_owned(),
                summary: "Qual é a função de ativação mais usada e…".to_owned(),
            },
            Owner::Draft {
                study: "ML".to_owned(),
                summary: "Veja".to_owned(),
            },
        ]
    );
}
