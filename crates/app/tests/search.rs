#![cfg(test)]

use std::io::Write as _;
use std::sync::{Arc, Mutex};

use adapter_embeddings::{Device, LocalEmbedder, ModelStore, SystemDisk, bge_m3};
use adapter_sqlite::Database;
use adapter_system::FileLog;
use app::{Layout, compose};
use brain::{Chunk, ChunkIndex, EmbedError, Embedder, Model, ModelName, QueryVector, RESULTS, Search};
use driving_desktop::assistant::Assistant;
use driving_desktop::search::Without;
use kernel::{ChunkId, IdGenerator, Sha256, SourceRef, SpaceId};
use spaces::{SpaceKind, Spaces};
use sync::CancelToken;
use testkit::SequentialIds;

struct World {
    database: Database,
    ids: SequentialIds,
    _folder: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        let folder = tempfile::tempdir().expect("tempdir");
        Self {
            database: Database::open(&folder.path().join("brain.db")).expect("database"),
            ids: SequentialIds::default(),
            _folder: folder,
        }
    }

    fn study(&self, name: &str) -> SpaceId {
        let repository = self.database.spaces();
        let spaces = Spaces::new(&repository, &self.ids);
        spaces.create(SpaceKind::Study, name).expect("study").id
    }

    fn add(&self, space: SpaceId, bodies: impl IntoIterator<Item = String>) -> Vec<Chunk> {
        let source = SourceRef::note(kernel::NoteId::from(self.ids.next_id()));
        let chunks: Vec<Chunk> = bodies
            .into_iter()
            .enumerate()
            .map(|(number, body)| {
                let mut hash = [0; 32];
                hash[..8].copy_from_slice(&number.to_be_bytes());
                Chunk {
                    id: ChunkId::from(self.ids.next_id()),
                    space,
                    source: source.clone(),
                    hash: Sha256::from_bytes(hash),
                    title: "Título".to_owned(),
                    headings: Vec::new(),
                    body,
                }
            })
            .collect();
        self.database.brain().replace(space, &source, &chunks).expect("chunks");
        chunks
    }

    fn found(&self, space: SpaceId, question: &str, vector: Option<QueryVector<'_>>) -> Vec<Chunk> {
        let repository = self.database.spaces();
        let scope = Spaces::new(&repository, &self.ids).search_scope(space).expect("scope");
        let index = self.database.brain();
        let found = Search::new(&index).run(&scope, question, vector).expect("search");
        found.into_iter().map(|one| one.chunk).collect()
    }
}

#[test]
fn espaco_pequeno_ao_lado_de_um_grande() {
    let world = World::new();
    let (french, ml) = (world.study("Francês"), world.study("ML"));
    let mine = world.add(french, (0..5).map(|n| format!("modelo de frase {n}")));
    let theirs = world.add(ml, (0..3000).map(|n| format!("modelo modelo modelo {n}")));
    let index = world.database.brain();
    let model = Model {
        name: ModelName("m".to_owned()),
        dimensions: 2,
    };
    index.register_model(&model).expect("model");
    // Every vector of the large space is nearer to the question than any of the small one.
    for (space, chunks, vector) in [(french, &mine, [0.0, 1.0]), (ml, &theirs, [1.0, 0.0])] {
        let vectors: Vec<_> = chunks.iter().map(|chunk| (chunk.clone(), vector.to_vec())).collect();
        index.store_vectors(space, &model.name, &vectors).expect("vectors");
    }
    let query = QueryVector {
        model: &model.name,
        values: &[1.0, 0.0],
    };

    for vector in [None, Some(query)] {
        let found = world.found(french, "modelo", vector);
        let mut bodies: Vec<&str> = found.iter().map(|chunk| chunk.body.as_str()).collect();
        bodies.sort_unstable();
        let expected: Vec<String> = (0..5).map(|n| format!("modelo de frase {n}")).collect();
        assert_eq!(bodies, expected);
    }
}

#[test]
fn ligatures_match_both_spellings_and_words_are_not_reduced_to_a_stem() {
    let world = World::new();
    let french = world.study("Francês");
    world.add(french, ["Le cœur bat.".to_owned()]);
    world.add(french, ["Ma soeur chante.".to_owned()]);
    world.add(french, ["Os gradientes convergiram.".to_owned()]);
    let count = |question: &str| world.found(french, question, None).len();

    assert_eq!(
        [count("coeur"), count("cœur"), count("sœur"), count("soeur")],
        [1, 1, 1, 1]
    );
    assert_eq!([count("gradientes"), count("gradiente"), count("convergir")], [1, 0, 0]);
}

#[test]
#[ignore = "needs the real model"]
fn com_o_modelo_real_outra_formulacao_e_outros_idiomas_sao_encontrados() {
    let folder = std::env::var_os("BRAIN_TEST_MODEL_FOLDER").expect("BRAIN_TEST_MODEL_FOLDER");
    let store = ModelStore::new(folder.into(), bge_m3(), "http://127.0.0.1:1", Arc::new(SystemDisk));
    let embedder = LocalEmbedder::new(Arc::new(store), Device::DirectMl);
    let model = embedder.installed().expect("the model is installed");
    let world = World::new();
    let ml = world.study("ML");
    let notes = [
        "A descida do gradiente ajusta os parâmetros em pequenos passos contrários à derivada da perda.",
        "Overfitting happens when a network memorizes the training examples and fails to generalize.",
        "L'apprentissage par renforcement entraîne un agent avec des récompenses.",
        "A fotossíntese transforma luz em energia química nas folhas.",
        "O contrato de aluguel vence em março e pode ser renovado.",
        "Os pesos da balança da cozinha foram calibrados ontem.",
        "A receita leva farinha, ovos e um pouco de açúcar.",
    ];
    let chunks = world.add(ml, notes.map(str::to_owned));
    let index = world.database.brain();
    index.register_model(&model).expect("model");
    let texts: Vec<String> = chunks.iter().map(|chunk| chunk.body.clone()).collect();
    let vectors = embedder.embed(&model, &texts).expect("vectors");
    let vectors: Vec<_> = chunks.iter().cloned().zip(vectors).collect();
    index.store_vectors(ml, &model.name, &vectors).expect("stored");

    for (question, target) in [
        ("como otimizar os pesos de um modelo aos poucos", 0),
        ("rede que decora os dados de treino", 1),
        ("aprendizado por reforço", 2),
    ] {
        let values = embedder
            .embed(&model, &[question.to_owned()])
            .expect("question")
            .remove(0);
        let query = QueryVector {
            model: &model.name,
            values: &values,
        };
        let found = world.found(ml, question, Some(query));
        let place = found.iter().position(|chunk| chunk.body == notes[target]);
        let repository = world.database.spaces();
        let scope = Spaces::new(&repository, &world.ids).search_scope(ml).expect("scope");
        let near = index.search_vectors(&scope, &model.name, &values, 10).expect("vectors");
        let meaning = near[0].hits.iter().position(|hit| hit.chunk == chunks[target].id);
        let words = world.found(ml, question, None);
        let words = words.iter().position(|chunk| chunk.body == notes[target]);
        let line = format!("{question}: words {words:?}, meaning {meaning:?}, hybrid {place:?}");
        writeln!(std::io::stdout(), "{line}").expect("report");
        assert!(meaning.is_some_and(|meaning| meaning < 3), "{question}: {meaning:?}");
        assert!(place.is_some(), "{question}: the note does not show up");
    }
    embedder.release();
}

// A model of the app's catalogue as it changes from one version to the next.
struct Versions {
    current: &'static str,
    on_disk: Mutex<Vec<&'static str>>,
    computed: Mutex<Vec<String>>,
    after_first: Box<dyn Fn() + Send + Sync>,
}

impl Versions {
    fn holding(current: &'static str, on_disk: &[&'static str]) -> Self {
        Self {
            current,
            on_disk: Mutex::new(on_disk.to_vec()),
            computed: Mutex::default(),
            after_first: Box::new(|| {}),
        }
    }

    fn on_disk(&self) -> Vec<&'static str> {
        self.on_disk.lock().expect("disk").clone()
    }

    fn last(&self) -> Option<String> {
        self.computed.lock().expect("computed").last().cloned()
    }
}

fn version(name: &str) -> Model {
    Model {
        name: ModelName(name.to_owned()),
        dimensions: 2,
    }
}

impl Embedder for Versions {
    fn installed(&self) -> Option<Model> {
        self.on_disk().contains(&self.current).then(|| version(self.current))
    }

    fn embed(&self, model: &Model, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        if !self.on_disk().contains(&model.name.0.as_str()) {
            return Err(EmbedError::Missing);
        }
        let first = self.computed.lock().expect("computed").is_empty();
        self.computed.lock().expect("computed").push(model.name.0.clone());
        if first {
            (self.after_first)();
        }
        Ok(texts.iter().map(|_| vec![1.0, 0.0]).collect())
    }

    fn release(&self) {}

    fn retire(&self, kept: &Model) {
        self.on_disk.lock().expect("disk").retain(|name| *name == kept.name.0);
    }
}

#[test]
fn na_troca_de_modelo_a_busca_usa_o_anterior_ate_a_reindexacao_terminar() {
    let folder = tempfile::tempdir().expect("home");
    let layout = Layout::new(folder.path().to_owned());
    let services = compose(&layout, FileLog::new(layout.logs.clone(), 1 << 20, 2))
        .unwrap_or_else(|failure| panic!("{}", failure.message));
    let ml = services.spaces().create(SpaceKind::Study, "ML").expect("study").id;
    let mut assistant = services.assistant.clone();
    let ids = SequentialIds::default();
    let source = SourceRef::note(kernel::NoteId::from(ids.next_id()));
    let chunks: Vec<Chunk> = (0..40_u8)
        .map(|number| Chunk {
            id: ChunkId::from(ids.next_id()),
            space: ml,
            source: source.clone(),
            hash: Sha256::from_bytes([number; 32]),
            title: String::new(),
            headings: Vec::new(),
            body: format!("trecho {number}"),
        })
        .collect();
    assistant.index.replace(ml, &source, &chunks).expect("chunks");
    let scope = services.spaces().search_scope(ml).expect("scope");
    let active = |assistant: &Assistant| {
        assistant
            .index
            .active_model()
            .expect("active")
            .map(|model| model.name.0)
    };
    // Nothing matches by words: what comes back was found by meaning.
    let ask = |assistant: &Assistant| {
        let found = assistant.find_meaning(&scope, "inexistente").expect("search");
        found.map(|found| found.len())
    };
    let index = |assistant: &Assistant, cancel: &CancelToken| {
        assistant.index(&[ml], false, cancel).expect("indexed");
    };

    assistant.embedder = Arc::new(Versions::holding("antigo", &["antigo"]));
    index(&assistant, &CancelToken::default());
    assert_eq!(active(&assistant).as_deref(), Some("antigo"));

    let cancel = CancelToken::default();
    let mut interrupted = Versions::holding("novo", &["antigo", "novo"]);
    let stop = cancel.clone();
    interrupted.after_first = Box::new(move || stop.cancel());
    let interrupted = Arc::new(interrupted);
    assistant.embedder = interrupted.clone();
    index(&assistant, &cancel);
    assert_eq!(active(&assistant).as_deref(), Some("antigo"));
    assert_eq!(interrupted.on_disk(), ["antigo", "novo"]);
    assert_eq!(ask(&assistant), Ok(RESULTS));
    assert_eq!(interrupted.last().as_deref(), Some("antigo"));

    // As on the next start of the app, with no question just asked.
    assistant.model_lease = Arc::default();
    let resumed = Arc::new(Versions::holding("novo", &["antigo", "novo"]));
    assistant.embedder = resumed.clone();
    index(&assistant, &CancelToken::default());
    assert_eq!(active(&assistant).as_deref(), Some("novo"));
    assert_eq!(resumed.on_disk(), ["novo"], "the previous one left the disk");
    assert_eq!(ask(&assistant), Ok(RESULTS));
    assert_eq!(resumed.last().as_deref(), Some("novo"));

    assistant.embedder = Arc::new(Versions::holding("outro", &["outro"]));
    assert_eq!(ask(&assistant), Err(Without::PreviousModel));
    assistant.embedder = Arc::new(Versions::holding("outro", &[]));
    assert_eq!(ask(&assistant), Err(Without::Model));
}
