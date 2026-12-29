#![cfg(test)]

use adapter_sqlite::Database;
use rusqlite::{Connection, ErrorCode};
use tempfile::TempDir;

const ML: &str = "0190b8a4-7c2e-7f31-9a4b-000000000001";
const STATS: &str = "0190b8a4-7c2e-7f31-9a4b-000000000002";
const FRENCH: &str = "0190b8a4-7c2e-7f31-9a4b-000000000003";
const SOURCE: &str = "0190b8a4-7c2e-7f31-9a4b-000000000011";
const NEIGHBOR: &str = "0190b8a4-7c2e-7f31-9a4b-000000000012";
const FOREIGN: &str = "0190b8a4-7c2e-7f31-9a4b-000000000013";

struct Fixture {
    connection: Connection,
    _dir: TempDir,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    Database::open(&path).expect("open");
    let connection = Connection::open(&path).expect("raw");
    connection.pragma_update(None, "foreign_keys", true).expect("pragma");
    let fixture = Fixture { _dir: dir, connection };
    for (id, name) in [(ML, "ml"), (STATS, "stats"), (FRENCH, "french")] {
        fixture.ok(&format!(
            "INSERT INTO space VALUES ('{id}', 'study', '{name}', '{name}', 0)"
        ));
    }
    fixture.ok(&format!("INSERT INTO space_link VALUES ('{ML}', '{STATS}')"));
    for (id, space) in [(SOURCE, ML), (NEIGHBOR, STATS), (FOREIGN, FRENCH)] {
        fixture.ok(&note(id, space, "user"));
    }
    fixture
}

fn note(id: &str, space: &str, author: &str) -> String {
    format!("INSERT INTO note VALUES ('{id}', '{space}', 't', 't', 'texto', '{author}', 0, 1, 1, NULL, 1)")
}

fn link(title: &str, target: Option<(&str, &str)>) -> String {
    let target = target.map_or("NULL, NULL".to_owned(), |(note, space)| format!("'{note}', '{space}'"));
    format!("INSERT INTO note_link VALUES ('{SOURCE}', '{ML}', '{title}', '{title}', {target})")
}

impl Fixture {
    fn ok(&self, sql: &str) {
        self.connection.execute_batch(sql).expect(sql);
    }

    fn refused(&self, sql: &str) {
        let error = self.connection.execute_batch(sql).expect_err(sql);
        assert_eq!(
            error.sqlite_error_code(),
            Some(ErrorCode::ConstraintViolation),
            "{sql}: {error}"
        );
    }

    fn strings(&self, sql: &str) -> Vec<String> {
        let mut statement = self.connection.prepare(sql).expect(sql);
        let rows = statement.query_map([], |row| row.get(0)).expect(sql);
        rows.map(|row| row.expect("row")).collect()
    }

    fn count(&self, table: &str) -> i64 {
        let sql = format!("SELECT count(*) FROM {table}");
        self.connection.query_row(&sql, [], |row| row.get(0)).expect("count")
    }
}

#[test]
fn migracoes_criam_as_tabelas_estritas_do_design() {
    let fixture = fixture();

    let tables = fixture.strings(
        "SELECT name FROM pragma_table_list WHERE schema = 'main' AND type = 'table' AND strict = 1 ORDER BY name",
    );

    assert_eq!(
        tables,
        [
            "annotation",
            "annotation_class",
            "attachment",
            "backup_run",
            "book",
            "calendar_source",
            "card",
            "card_draft",
            "card_image",
            "card_state",
            "chunk",
            "chunk_space",
            "class_book",
            "class_event",
            "class_rule",
            "draft_image",
            "embedding_model",
            "eval_question",
            "eval_run",
            "graph_edge",
            "graph_node",
            "job",
            "memory_model",
            "model_activation",
            "model_evaluation",
            "model_option",
            "note",
            "note_link",
            "note_tag",
            "note_template",
            "project_note",
            "project_repo",
            "review_log",
            "setting",
            "space",
            "space_link",
            "study_book",
            "study_option",
            "sync_item",
            "sync_run"
        ]
    );
    assert_eq!(
        fixture.strings("SELECT CAST(user_version AS TEXT) FROM pragma_user_version"),
        ["11"]
    );
}

#[test]
fn toda_tabela_de_conteudo_exige_space_id() {
    let fixture = fixture();

    for table in [
        "annotation",
        "attachment",
        "card",
        "card_draft",
        "card_image",
        "card_state",
        "chunk",
        "chunk_space",
        "class_rule",
        "draft_image",
        "eval_question",
        "graph_edge",
        "graph_node",
        "job",
        "model_activation",
        "model_evaluation",
        "model_option",
        "note",
        "note_link",
        "note_tag",
        "note_template",
        "project_note",
        "project_repo",
        "review_log",
        "study_book",
        "study_option",
        "sync_item",
        "sync_run",
    ] {
        let columns = fixture.strings(&format!(
            "SELECT name FROM pragma_table_info('{table}') WHERE name = 'space_id' AND \"notnull\" = 1"
        ));
        assert_eq!(columns, ["space_id"], "{table}");
    }
    fixture.refused(&format!(
        "INSERT INTO note VALUES ('{ML}', NULL, 't', 't', '', 'user', 0, 1, 1, NULL, 1)"
    ));
    fixture.refused(&note(ML, "0190b8a4-7c2e-7f31-9a4b-0000000000ff", "user"));
}

#[test]
fn nota_tem_autoria_e_data_de_exclusao() {
    let fixture = fixture();
    let other = "0190b8a4-7c2e-7f31-9a4b-000000000014";

    fixture.refused(&note(other, ML, "robot"));
    fixture.ok(&note(other, ML, "tool"));
    fixture.ok(&format!("UPDATE note SET deleted_at = 5 WHERE id = '{other}'"));
}

#[test]
fn nota_nao_muda_de_espaco() {
    let fixture = fixture();
    let template = "0190b8a4-7c2e-7f31-9a4b-000000000031";
    fixture.ok(&format!(
        "INSERT INTO note_template VALUES ('{template}', '{ML}', 'n', 'n', '')"
    ));

    fixture.refused(&format!("UPDATE note SET space_id = '{STATS}' WHERE id = '{SOURCE}'"));
    fixture.refused(&format!(
        "UPDATE note_template SET space_id = '{STATS}' WHERE id = '{template}'"
    ));
    fixture.ok(&format!(
        "UPDATE note SET space_id = '{ML}', title = 'novo' WHERE id = '{SOURCE}'"
    ));
}

#[test]
fn tag_e_anexo_nao_cruzam_espacos() {
    let fixture = fixture();
    let hash = "a".repeat(64);
    let attachment = |id: &str, space: &str| {
        format!("INSERT INTO attachment VALUES ('{id}', '{space}', '{SOURCE}', '{hash}', 'image/png', 'i.png', 1)")
    };
    let first = "0190b8a4-7c2e-7f31-9a4b-000000000021";

    fixture.refused(&format!(
        "INSERT INTO note_tag VALUES ('{SOURCE}', '{STATS}', 'x', 'x')"
    ));
    fixture.ok(&format!("INSERT INTO note_tag VALUES ('{SOURCE}', '{ML}', 'x', 'x')"));
    fixture.refused(&attachment(first, FRENCH));
    fixture.ok(&attachment(first, ML));
    fixture.refused(&attachment("0190b8a4-7c2e-7f31-9a4b-000000000022", ML));
}

#[test]
fn ligacao_entre_notas_so_cruza_espacos_ligados() {
    let fixture = fixture();

    fixture.ok(&link("ausente", None));
    fixture.ok(&link("ligada", Some((NEIGHBOR, STATS))));
    fixture.refused(&link("alheia", Some((FOREIGN, FRENCH))));
    fixture.refused(&link("disfarcada", Some((FOREIGN, ML))));
    fixture.refused(&link("pela-metade", None).replace("NULL, NULL", &format!("'{NEIGHBOR}', NULL")));
    fixture.refused(&format!(
        "UPDATE note_link SET target_note_id = '{FOREIGN}', target_space_id = '{FRENCH}' \
         WHERE target_title = 'ausente'"
    ));
    fixture.refused(&format!(
        "UPDATE note_link SET space_id = '{STATS}' WHERE target_title = 'ausente'"
    ));
    assert_eq!(fixture.count("note_link"), 2);
}

#[test]
fn apagar_o_destino_deixa_a_ligacao_como_nao_encontrada() {
    let fixture = fixture();
    fixture.ok(&link("ligada", Some((NEIGHBOR, STATS))));

    fixture.ok(&format!("DELETE FROM note WHERE id = '{NEIGHBOR}'"));

    let unresolved = "note_link WHERE target_note_id IS NULL AND target_space_id IS NULL";
    assert_eq!(fixture.count(unresolved), 1);
}

#[test]
fn apagar_a_nota_remove_suas_ligacoes_tags_e_anexos() {
    let fixture = fixture();
    let hash = "b".repeat(64);
    fixture.ok(&link("ligada", Some((NEIGHBOR, STATS))));
    fixture.ok(&format!("INSERT INTO note_tag VALUES ('{SOURCE}', '{ML}', 'x', 'x')"));
    fixture.ok(&format!(
        "INSERT INTO attachment VALUES ('{ML}', '{ML}', '{SOURCE}', '{hash}', 'image/png', 'i.png', 1)"
    ));

    fixture.ok(&format!("DELETE FROM note WHERE id = '{SOURCE}'"));

    for table in ["note_link", "note_tag", "attachment"] {
        assert_eq!(fixture.count(table), 0, "{table}");
    }
}

#[test]
fn o_banco_recusa_ligacao_consigo_mesmo_invertida_ou_repetida() {
    let fixture = fixture();

    fixture.refused(&format!("INSERT INTO space_link VALUES ('{ML}', '{ML}')"));
    fixture.refused(&format!("INSERT INTO space_link VALUES ('{FRENCH}', '{ML}')"));
    fixture.refused(&format!("INSERT INTO space_link VALUES ('{ML}', '{STATS}')"));
}

#[test]
fn o_banco_garante_nome_unico_entre_ativos_e_nao_apaga_espaco_com_conteudo() {
    let fixture = fixture();
    let other = "0190b8a4-7c2e-7f31-9a4b-000000000004";
    let insert = |archived: i32| format!("INSERT INTO space VALUES ('{other}', 'study', 'ML', 'ml', {archived})");

    fixture.refused(&insert(0));
    fixture.ok(&insert(1));
    fixture.refused(&format!("UPDATE space SET archived = 0 WHERE id = '{other}'"));
    fixture.refused(&format!("DELETE FROM space WHERE id = '{ML}'"));
}

const ANNOTATION: &str = "0190b8a4-7c2e-7f31-9a4b-000000000041";

fn book_hash() -> String {
    "c".repeat(64)
}

fn annotation(id: &str, space: &str, kind: &str, color: &str) -> String {
    let hash = book_hash();
    format!(
        "INSERT INTO annotation VALUES \
         ('{id}', '{space}', '{hash}', '{kind}', {color}, 'epubcfi(/6/4)', 'q', '', '', '', NULL, 1, 1, 1)"
    )
}

fn with_book() -> Fixture {
    let fixture = fixture();
    let hash = book_hash();
    fixture.ok(&format!(
        "INSERT INTO book VALUES ('{hash}', 10, 't', '', NULL, NULL, NULL)"
    ));
    fixture.ok(&format!(
        "INSERT INTO study_book VALUES ('{ML}', '{hash}', 'a', NULL, 1)"
    ));
    fixture
}

#[test]
fn anotacao_nao_cruza_estudos() {
    let fixture = with_book();
    let hash = book_hash();

    fixture.refused(&annotation(ANNOTATION, STATS, "underline", "NULL"));
    fixture.ok(&format!(
        "INSERT INTO study_book VALUES ('{STATS}', '{hash}', 'b', NULL, 1)"
    ));
    fixture.ok(&annotation(ANNOTATION, ML, "underline", "NULL"));
    fixture.refused(&format!(
        "UPDATE annotation SET space_id = '{STATS}' WHERE id = '{ANNOTATION}'"
    ));
    fixture.refused(&format!(
        "UPDATE study_book SET space_id = '{FRENCH}' WHERE space_id = '{STATS}'"
    ));
}

#[test]
fn so_estudo_recebe_livro() {
    let fixture = with_book();
    let hash = book_hash();
    let project = "0190b8a4-7c2e-7f31-9a4b-000000000005";
    fixture.ok(&format!(
        "INSERT INTO space VALUES ('{project}', 'project', 'p', 'p', 0)"
    ));

    fixture.refused(&format!(
        "INSERT INTO study_book VALUES ('{project}', '{hash}', 'a', NULL, 1)"
    ));
}

#[test]
fn livro_com_anotacoes_nao_pode_ser_apagado_por_baixo() {
    let fixture = with_book();
    fixture.ok(&annotation(ANNOTATION, ML, "bookmark", "NULL"));

    fixture.refused(&format!("DELETE FROM study_book WHERE space_id = '{ML}'"));
    fixture.refused(&format!("DELETE FROM book WHERE sha256 = '{}'", book_hash()));
    assert_eq!(fixture.count("annotation"), 1);
}

#[test]
fn so_o_realce_tem_cor() {
    let fixture = with_book();

    fixture.refused(&annotation(ANNOTATION, ML, "highlight", "NULL"));
    fixture.refused(&annotation(ANNOTATION, ML, "underline", "'yellow'"));
    fixture.refused(&annotation(ANNOTATION, ML, "highlight", "'black'"));
    fixture.refused(&annotation(ANNOTATION, ML, "strike", "NULL"));
    fixture.ok(&annotation(ANNOTATION, ML, "highlight", "'yellow'"));
}

#[test]
fn historico_de_modelos_e_so_de_inclusao() {
    let fixture = fixture();
    fixture.ok("INSERT INTO memory_model VALUES ('padrao', 'fsrs-7', '1', 1)");
    fixture.ok(&format!(
        "INSERT INTO model_evaluation VALUES \
         (1, '{ML}', 1, 1, 400, 400, 100, 'padrao', 0.4, 0.4, 0, -1, 1, 0.4, 0, -1, 1, NULL)"
    ));
    fixture.ok(&format!(
        "INSERT INTO model_activation VALUES (1, '{ML}', 1, 'pinned', 'padrao', 'default', 'padrao', 'default')"
    ));

    for table in ["model_evaluation", "model_activation"] {
        fixture.refused(&format!("UPDATE {table} SET at = 2"));
        fixture.refused(&format!("DELETE FROM {table}"));
        fixture.refused(&format!("INSERT OR REPLACE INTO {table} SELECT * FROM {table}"));
    }
    fixture.refused(&format!(
        "INSERT INTO model_activation VALUES (2, '{ML}', 1, 'pinned', 'outro', 'default', 'padrao', 'default')"
    ));
}

const CLASS: &str = "0190b8a4-7c2e-7f31-9a4b-000000000051";
const OTHER_CLASS: &str = "0190b8a4-7c2e-7f31-9a4b-000000000052";
const OTHER_MARK: &str = "0190b8a4-7c2e-7f31-9a4b-000000000042";

fn class_event(id: &str) -> String {
    format!(
        "INSERT INTO class_event VALUES ('{id}', 'aulas', '{id}', 'ML T1', 1, 2, 0, 0, NULL, NULL, NULL, NULL, NULL)"
    )
}

fn with_marked_class() -> Fixture {
    let fixture = with_book();
    let hash = book_hash();
    fixture.ok(&format!(
        "INSERT INTO study_book VALUES ('{STATS}', '{hash}', 'b', NULL, 1)"
    ));
    fixture.ok(&annotation(ANNOTATION, ML, "underline", "NULL"));
    fixture.ok(&annotation(OTHER_MARK, STATS, "underline", "NULL"));
    fixture.ok(&class_event(CLASS));
    fixture.ok(&class_event(OTHER_CLASS));
    fixture.ok(&held(ANNOTATION, ML, CLASS));
    fixture
}

fn held(annotation: &str, space: &str, class: &str) -> String {
    format!("INSERT INTO annotation_class VALUES ('{annotation}', '{space}', '{class}')")
}

#[test]
fn a_aula_com_marcacao_nao_e_apagada_por_baixo() {
    let fixture = with_marked_class();
    fixture.refused(&format!("DELETE FROM class_event WHERE id = '{CLASS}'"));
    fixture.ok(&format!("DELETE FROM class_event WHERE id = '{OTHER_CLASS}'"));
    assert_eq!(fixture.count("annotation_class"), 1);
}

#[test]
fn apagar_a_marcacao_apaga_o_vinculo() {
    let fixture = with_marked_class();
    fixture.ok(&format!("DELETE FROM annotation WHERE id = '{ANNOTATION}'"));
    assert_eq!(fixture.count("annotation_class"), 0);
    assert_eq!(fixture.count("class_event"), 2);
}

#[test]
fn tirar_o_livro_do_estudo_apaga_vinculos_e_ultimo_livro() {
    let fixture = with_marked_class();
    let hash = book_hash();
    fixture.ok(&format!("INSERT INTO class_book VALUES ('{CLASS}', '{ML}', '{hash}')"));
    fixture.ok(&format!("DELETE FROM annotation WHERE space_id = '{ML}'"));
    fixture.ok(&format!("DELETE FROM study_book WHERE space_id = '{ML}'"));
    assert_eq!((fixture.count("annotation_class"), fixture.count("class_book")), (0, 0));
    assert_eq!((fixture.count("class_event"), fixture.count("annotation")), (2, 1));
}

#[test]
fn o_vinculo_nao_aceita_aula_de_outro_espaco() {
    let fixture = with_marked_class();
    fixture.refused(&held(OTHER_MARK, STATS, CLASS));
    fixture.refused(&held(OTHER_MARK, ML, OTHER_CLASS));
    fixture.ok(&held(OTHER_MARK, STATS, OTHER_CLASS));
    fixture.refused(&format!(
        "UPDATE annotation_class SET class_id = '{CLASS}' WHERE annotation_id = '{OTHER_MARK}'"
    ));
    for column in ["note", "reserved"] {
        let fixture = with_marked_class();
        fixture.ok(&format!(
            "UPDATE class_event SET {column}_id = '{SOURCE}', {column}_space_id = '{ML}' WHERE id = '{OTHER_CLASS}'"
        )
        .replace("reserved_id", "reserved_note_id"));
        fixture.refused(&held(OTHER_MARK, STATS, OTHER_CLASS));
        fixture.ok(&format!("UPDATE annotation_class SET class_id = '{OTHER_CLASS}'"));
    }
}
