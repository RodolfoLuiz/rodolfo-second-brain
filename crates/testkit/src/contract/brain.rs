use brain::{
    Authorship, Chunk, ChunkIndex, GraphError, GraphRepository, IndexError, Model, ModelName, Neighbor, Node, NodeKind,
    SpaceHits,
};
use kernel::{ChunkId, IdGenerator, NodeId, NoteId, Sha256, SourceRef, SpaceId};
use spaces::{SearchScope, SpaceKind, SpaceRepository, Spaces};

use crate::SequentialIds;

type Outcome = Result<(), IndexError>;
type Graphed = Result<(), GraphError>;

pub struct BrainWorld<B, S> {
    pub brain: B,
    pub spaces: S,
    pub ids: SequentialIds,
}

#[macro_export]
macro_rules! brain_contract {
    ($world:expr) => {
        $crate::brain_contract!(
            @cases $world; ::brain::IndexError;
            grava_e_le_somente_dentro_do_escopo,
            substituir_mantem_o_id_dos_trechos_iguais_e_retira_os_outros,
            substituir_e_remover_podem_ser_repetidos,
            trecho_de_outro_dono_e_recusado,
            busca_ignora_acentos_e_maiusculas,
            busca_trata_a_pergunta_como_texto,
            uma_lista_por_espaco_do_escopo_com_a_origem_primeiro,
            ligacao_nao_e_transitiva_e_arquivado_sai,
            vetores_exigem_modelo_e_dimensao,
            so_troca_de_modelo_com_todos_os_vetores,
            busca_vetorial_ordena_por_cosseno_dentro_do_escopo,
            titulo_alterado_pede_novo_vetor_e_remover_apaga
        );
        $crate::brain_contract!(
            @cases $world; ::brain::GraphError;
            o_mesmo_item_mantem_o_id,
            conceito_de_mesmo_nome_em_dois_espacos_sao_dois_itens,
            relacoes_mostram_direcao_e_autoria,
            relacao_so_liga_itens_do_mesmo_espaco,
            remover_item_apaga_suas_relacoes
        );
    };
    (@cases $world:expr; $error:ty; $($case:ident),+) => {$(
        #[test]
        fn $case() -> Result<(), $error> {
            // Kept whole: destructuring would drop the guard before the world.
            let made = $world;
            $crate::contract::brain::$case(&made.0)
        }
    )+};
}

impl<B, S: SpaceRepository> BrainWorld<B, S> {
    fn all(&self) -> Spaces<'_> {
        Spaces::new(&self.spaces, &self.ids)
    }

    pub fn study(&self, name: &str) -> SpaceId {
        match self.all().create(SpaceKind::Study, name) {
            Ok(space) => space.id,
            Err(error) => panic!("space {name}: {error}"),
        }
    }

    pub fn link(&self, one: SpaceId, other: SpaceId) {
        if let Err(error) = self.all().link(one, other) {
            panic!("link: {error}");
        }
    }

    pub fn archive(&self, space: SpaceId) {
        if let Err(error) = self.all().archive(space) {
            panic!("archive: {error}");
        }
    }

    pub fn scope(&self, space: SpaceId) -> SearchScope {
        match self.all().search_scope(space) {
            Ok(scope) => scope,
            Err(error) => panic!("scope: {error}"),
        }
    }

    pub fn source(&self) -> SourceRef {
        SourceRef::note(NoteId::from(self.ids.next_id()))
    }

    pub fn chunk(&self, space: SpaceId, source: &SourceRef, mark: u8, body: &str) -> Chunk {
        Chunk {
            id: ChunkId::from(self.ids.next_id()),
            space,
            source: source.clone(),
            hash: Sha256::from_bytes([mark; 32]),
            title: "Título".to_owned(),
            headings: vec!["Seção".to_owned()],
            body: body.to_owned(),
        }
    }
}

impl<B: ChunkIndex, S: SpaceRepository> BrainWorld<B, S> {
    pub fn index(&self, space: SpaceId, body: &str) -> Result<Chunk, IndexError> {
        let source = self.source();
        let chunk = self.chunk(space, &source, 1, body);
        self.brain.replace(space, &source, std::slice::from_ref(&chunk))?;
        Ok(chunk)
    }

    fn found(&self, space: SpaceId, question: &str) -> Result<Vec<ChunkId>, IndexError> {
        Ok(ids(self.brain.search_text(&self.scope(space), question, 50)?))
    }
}

fn ids(lists: Vec<SpaceHits>) -> Vec<ChunkId> {
    lists
        .into_iter()
        .flat_map(|list| list.hits)
        .map(|hit| hit.chunk)
        .collect()
}

fn model(name: &str, dimensions: usize) -> Model {
    Model {
        name: ModelName(name.to_owned()),
        dimensions,
    }
}

pub fn grava_e_le_somente_dentro_do_escopo<B: ChunkIndex, S: SpaceRepository>(world: &BrainWorld<B, S>) -> Outcome {
    let (ml, french) = (world.study("ML"), world.study("Francês"));
    let ours = world.index(ml, "nosso")?;
    let other = world.index(ml, "outro")?;
    let theirs = world.index(french, "alheio")?;

    let found = world.brain.chunks(&world.scope(ml), &[other.id, theirs.id, ours.id])?;

    assert_eq!(found, [other, ours]);
    Ok(())
}

pub fn substituir_mantem_o_id_dos_trechos_iguais_e_retira_os_outros<B: ChunkIndex, S: SpaceRepository>(
    world: &BrainWorld<B, S>,
) -> Outcome {
    let ml = world.study("ML");
    let source = world.source();
    let kept = world.chunk(ml, &source, 1, "fica");
    let gone = world.chunk(ml, &source, 2, "antigo");
    world.brain.replace(ml, &source, &[kept.clone(), gone.clone()])?;
    let again = world.chunk(ml, &source, 1, "fica");
    let new = world.chunk(ml, &source, 3, "recente");

    world.brain.replace(ml, &source, &[again.clone(), new.clone()])?;

    let asked = [kept.id, gone.id, again.id, new.id];
    assert_eq!(
        world.brain.chunks(&world.scope(ml), &asked)?,
        [kept.clone(), new.clone()]
    );
    assert_eq!(world.found(ml, "antigo")?, []);
    assert_eq!(world.found(ml, "fica")?, [kept.id]);
    assert_eq!(world.found(ml, "recente")?, [new.id]);
    Ok(())
}

pub fn substituir_e_remover_podem_ser_repetidos<B: ChunkIndex, S: SpaceRepository>(
    world: &BrainWorld<B, S>,
) -> Outcome {
    let ml = world.study("ML");
    let source = world.source();
    let chunk = world.chunk(ml, &source, 1, "palavra");
    let twice = world.chunk(ml, &source, 1, "palavra");

    world.brain.replace(ml, &source, &[chunk.clone(), twice])?;
    world.brain.replace(ml, &source, std::slice::from_ref(&chunk))?;
    assert_eq!(world.found(ml, "palavra")?, [chunk.id]);
    world.brain.remove(ml, &source)?;
    world.brain.remove(ml, &source)?;

    assert_eq!(world.found(ml, "palavra")?, []);
    assert_eq!(world.brain.chunks(&world.scope(ml), &[chunk.id])?, []);
    Ok(())
}

pub fn trecho_de_outro_dono_e_recusado<B: ChunkIndex, S: SpaceRepository>(world: &BrainWorld<B, S>) -> Outcome {
    let (ml, french) = (world.study("ML"), world.study("Francês"));
    let source = world.source();
    let foreign = world.chunk(french, &source, 1, "alheio");
    let misplaced = world.chunk(ml, &world.source(), 1, "trocado");

    for chunk in [foreign, misplaced] {
        assert_eq!(world.brain.replace(ml, &source, &[chunk]), Err(IndexError::WrongOwner));
    }
    assert_eq!(world.found(ml, "alheio trocado")?, []);
    assert_eq!(world.found(french, "alheio")?, []);
    Ok(())
}

pub fn busca_ignora_acentos_e_maiusculas<B: ChunkIndex, S: SpaceRepository>(world: &BrainWorld<B, S>) -> Outcome {
    let ml = world.study("ML");
    let portuguese = world.index(ml, "A Atenção é calculada por produto interno.")?;
    let english = world.index(ml, "Gradient descent minimizes the loss.")?;
    let french = world.index(ml, "L'élève révise à côté de la fenêtre.")?;

    for (question, expected) in [
        ("atencao", portuguese.id),
        ("ATENÇÃO", portuguese.id),
        ("GRADIENT Descent", english.id),
        ("eleve", french.id),
        ("fenetre", french.id),
        ("l’élève", french.id),
    ] {
        assert_eq!(world.found(ml, question)?.first(), Some(&expected), "{question}");
    }
    Ok(())
}

pub fn busca_trata_a_pergunta_como_texto<B: ChunkIndex, S: SpaceRepository>(world: &BrainWorld<B, S>) -> Outcome {
    let ml = world.study("ML");
    let operators = world.index(ml, "portas AND e OR, depois NOT e NEAR no circuito")?;
    let acronym = world.index(ml, "o modelo bge-m3 usa RRF e C++")?;

    for question in [
        "AND",
        "NOT NEAR",
        "portas NOT circuito",
        "\"circuito",
        "circuito*",
        "NEAR(no circuito, 3)",
        "^portas",
    ] {
        assert_eq!(world.found(ml, question)?.first(), Some(&operators.id), "{question}");
    }
    assert_eq!(world.found(ml, "body:portas")?, []);
    for question in ["RRF", "rrf?", "bge-m3", "C++", "\"bge-m3\""] {
        assert_eq!(world.found(ml, question)?, [acronym.id], "{question}");
    }
    for question in ["", "   ", "\"", "* ( ) - : ^ +"] {
        assert_eq!(world.found(ml, question)?, [], "{question:?}");
    }
    Ok(())
}

pub fn uma_lista_por_espaco_do_escopo_com_a_origem_primeiro<B: ChunkIndex, S: SpaceRepository>(
    world: &BrainWorld<B, S>,
) -> Outcome {
    let (stats, ml) = (world.study("Estatística"), world.study("ML"));
    world.link(ml, stats);
    let first = world.index(stats, "modelo linear")?;
    let second = world.index(ml, "modelo neural")?;
    let third = world.index(ml, "outro modelo")?;

    let lists = world.brain.search_text(&world.scope(ml), "modelo", 1)?;

    assert_eq!(lists.iter().map(|list| list.space).collect::<Vec<_>>(), [ml, stats]);
    assert_eq!(lists[0].hits.len(), 1);
    assert!([second.id, third.id].contains(&lists[0].hits[0].chunk));
    assert_eq!(ids(vec![lists[1].clone()]), [first.id]);
    Ok(())
}

pub fn ligacao_nao_e_transitiva_e_arquivado_sai<B: ChunkIndex, S: SpaceRepository>(
    world: &BrainWorld<B, S>,
) -> Outcome {
    let (a, b, c) = (world.study("A"), world.study("B"), world.study("C"));
    world.link(a, b);
    world.link(b, c);
    let in_a = world.index(a, "cadeia")?;
    let in_b = world.index(b, "cadeia")?;
    let in_c = world.index(c, "cadeia")?;

    assert_eq!(world.found(a, "cadeia")?, [in_a.id, in_b.id]);
    assert_eq!(world.brain.chunks(&world.scope(a), &[in_c.id])?, []);
    world.archive(b);
    assert_eq!(world.found(a, "cadeia")?, [in_a.id]);
    assert_eq!(world.found(c, "cadeia")?, [in_c.id]);
    Ok(())
}

pub fn vetores_exigem_modelo_e_dimensao<B: ChunkIndex, S: SpaceRepository>(world: &BrainWorld<B, S>) -> Outcome {
    let ml = world.study("ML");
    let chunk = world.index(ml, "texto")?;
    let unknown = ModelName("nenhum".to_owned());
    let three = model("três", 3);

    assert_eq!(
        world.brain.store_vectors(ml, &unknown, &[(chunk.clone(), vec![1.0])]),
        Err(IndexError::UnknownModel)
    );
    assert_eq!(
        world.brain.search_vectors(&world.scope(ml), &unknown, &[1.0], 5),
        Err(IndexError::UnknownModel)
    );
    world.brain.register_model(&three)?;
    world.brain.register_model(&three)?;
    assert_eq!(
        world.brain.register_model(&model("três", 4)),
        Err(IndexError::ModelMismatch)
    );
    for bad in [vec![1.0, 0.0], vec![0.0, 0.0, 0.0], vec![1.0, f32::NAN, 0.0]] {
        assert_eq!(
            world
                .brain
                .store_vectors(ml, &three.name, &[(chunk.clone(), bad.clone())]),
            Err(IndexError::InvalidVector)
        );
        assert_eq!(
            world.brain.search_vectors(&world.scope(ml), &three.name, &bad, 5),
            Err(IndexError::InvalidVector)
        );
    }
    let french = world.study("Francês");
    let theirs = world.index(french, "alheio")?;
    assert_eq!(
        world
            .brain
            .store_vectors(ml, &three.name, &[(theirs.clone(), vec![1.0, 0.0, 0.0])]),
        Err(IndexError::WrongOwner)
    );
    Ok(())
}

pub fn so_troca_de_modelo_com_todos_os_vetores<B: ChunkIndex, S: SpaceRepository>(world: &BrainWorld<B, S>) -> Outcome {
    let (ml, french) = (world.study("ML"), world.study("Francês"));
    let one = world.index(ml, "um")?;
    let two = world.index(french, "dois")?;
    let (old, new) = (model("antigo", 2), model("novo", 3));
    assert_eq!(world.brain.active_model()?, None);
    world.brain.register_model(&old)?;
    world
        .brain
        .store_vectors(ml, &old.name, &[(one.clone(), vec![1.0, 0.0])])?;
    assert_eq!(
        world.brain.activate_model(&old.name),
        Err(IndexError::Incomplete { missing: 1 })
    );
    world
        .brain
        .store_vectors(french, &old.name, &[(two.clone(), vec![1.0, 0.0])])?;
    world.brain.activate_model(&old.name)?;

    world.brain.register_model(&new)?;
    assert_eq!(
        world.brain.missing_vectors(ml, &new.name, 10)?,
        std::slice::from_ref(&one)
    );
    world
        .brain
        .store_vectors(ml, &new.name, &[(one.clone(), vec![1.0, 0.0, 0.0])])?;

    assert_eq!(world.brain.missing_vectors(ml, &new.name, 10)?, []);
    assert_eq!(
        world.brain.activate_model(&new.name),
        Err(IndexError::Incomplete { missing: 1 })
    );
    assert_eq!(world.brain.active_model()?, Some(old.clone()));
    let still = world
        .brain
        .search_vectors(&world.scope(french), &old.name, &[1.0, 0.0], 5)?;
    assert_eq!(ids(still), [two.id]);
    world
        .brain
        .store_vectors(french, &new.name, &[(two.clone(), vec![0.0, 1.0, 0.0])])?;
    world.brain.activate_model(&new.name)?;
    assert_eq!(world.brain.active_model()?, Some(new));
    Ok(())
}

pub fn busca_vetorial_ordena_por_cosseno_dentro_do_escopo<B: ChunkIndex, S: SpaceRepository>(
    world: &BrainWorld<B, S>,
) -> Outcome {
    let (ml, french) = (world.study("ML"), world.study("Francês"));
    let model = model("m", 3);
    world.brain.register_model(&model)?;
    let put = |space, vector: [f32; 3]| -> Result<ChunkId, IndexError> {
        let chunk = world.index(space, "texto")?;
        world
            .brain
            .store_vectors(space, &model.name, &[(chunk.clone(), vector.to_vec())])?;
        Ok(chunk.id)
    };
    let far = put(ml, [0.0, 1.0, 0.0])?;
    let near = put(ml, [9.0, 1.0, 0.0])?;
    let middle = put(ml, [1.0, 1.0, 0.0])?;
    put(french, [1.0, 0.0, 0.0])?;

    let lists = world
        .brain
        .search_vectors(&world.scope(ml), &model.name, &[1.0, 0.0, 0.0], 2)?;

    assert_eq!(lists.len(), 1);
    assert!(lists[0].hits[0].score > lists[0].hits[1].score);
    assert_eq!(ids(lists), [near, middle]);
    let all = world
        .brain
        .search_vectors(&world.scope(ml), &model.name, &[1.0, 0.0, 0.0], 10)?;
    assert_eq!(ids(all), [near, middle, far]);
    Ok(())
}

pub fn titulo_alterado_pede_novo_vetor_e_remover_apaga<B: ChunkIndex, S: SpaceRepository>(
    world: &BrainWorld<B, S>,
) -> Outcome {
    let ml = world.study("ML");
    let model = model("m", 2);
    world.brain.register_model(&model)?;
    let source = world.source();
    let mut chunk = world.chunk(ml, &source, 1, "corpo");
    world.brain.replace(ml, &source, std::slice::from_ref(&chunk))?;
    world
        .brain
        .store_vectors(ml, &model.name, &[(chunk.clone(), vec![1.0, 0.0])])?;
    let search = |question: &str| world.found(ml, question);
    assert_eq!(search("Título")?, [chunk.id]);

    let outdated = chunk.clone();
    chunk.title = "Renomeada".to_owned();
    world.brain.replace(ml, &source, std::slice::from_ref(&chunk))?;
    world
        .brain
        .store_vectors(ml, &model.name, &[(outdated, vec![1.0, 0.0])])?;

    assert_eq!(search("Título")?, []);
    assert_eq!(search("Renomeada")?, [chunk.id]);
    assert_eq!(
        world.brain.missing_vectors(ml, &model.name, 10)?,
        std::slice::from_ref(&chunk)
    );
    world
        .brain
        .store_vectors(ml, &model.name, &[(chunk.clone(), vec![1.0, 0.0])])?;
    world.brain.remove(ml, &source)?;
    let left = world
        .brain
        .search_vectors(&world.scope(ml), &model.name, &[1.0, 0.0], 5)?;
    assert_eq!(ids(left), []);
    world
        .brain
        .store_vectors(ml, &model.name, &[(chunk.clone(), vec![1.0, 0.0])])?;
    let left = world
        .brain
        .search_vectors(&world.scope(ml), &model.name, &[1.0, 0.0], 5)?;
    assert_eq!(ids(left), []);
    Ok(())
}

fn node<B, S: SpaceRepository>(world: &BrainWorld<B, S>, space: SpaceId, kind: NodeKind, key: &str) -> Node {
    Node {
        id: NodeId::from(world.ids.next_id()),
        space,
        kind,
        key: key.to_owned(),
        label: key.to_owned(),
    }
}

pub fn o_mesmo_item_mantem_o_id<B: GraphRepository, S: SpaceRepository>(world: &BrainWorld<B, S>) -> Graphed {
    let ml = world.study("ML");
    let first = world.brain.put_node(&node(world, ml, NodeKind::Concept, "atenção"))?;
    let mut renamed = node(world, ml, NodeKind::Concept, "atenção");
    renamed.label = "Atenção".to_owned();

    assert_eq!(world.brain.put_node(&renamed)?, first);

    let found = world.brain.find_nodes(&world.scope(ml), NodeKind::Concept, "atenção")?;
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].id, found[0].label.as_str()), (first, "Atenção"));
    assert_eq!(world.brain.find_nodes(&world.scope(ml), NodeKind::Tag, "atenção")?, []);
    Ok(())
}

pub fn conceito_de_mesmo_nome_em_dois_espacos_sao_dois_itens<B: GraphRepository, S: SpaceRepository>(
    world: &BrainWorld<B, S>,
) -> Graphed {
    let (ml, french) = (world.study("ML"), world.study("Francês"));
    let one = world.brain.put_node(&node(world, ml, NodeKind::Concept, "atenção"))?;
    let other = world
        .brain
        .put_node(&node(world, french, NodeKind::Concept, "atenção"))?;

    assert_ne!(one, other);
    let alone = world.brain.find_nodes(&world.scope(ml), NodeKind::Concept, "atenção")?;
    assert_eq!(alone.iter().map(|node| node.id).collect::<Vec<_>>(), [one]);
    assert_eq!(world.brain.relations(&world.scope(ml), one)?, []);
    assert_eq!(world.brain.relations(&world.scope(ml), other)?, []);
    world.link(ml, french);
    let both = world
        .brain
        .find_nodes(&world.scope(french), NodeKind::Concept, "atenção")?;
    assert_eq!(both.iter().map(|node| node.id).collect::<Vec<_>>(), [other, one]);
    assert_eq!(world.brain.relations(&world.scope(french), one)?, []);
    Ok(())
}

pub fn relacoes_mostram_direcao_e_autoria<B: GraphRepository, S: SpaceRepository>(world: &BrainWorld<B, S>) -> Graphed {
    let (ml, french) = (world.study("ML"), world.study("Francês"));
    let note = node(world, ml, NodeKind::Note, "nota");
    let tag = node(world, ml, NodeKind::Tag, "tag");
    let concept = node(world, ml, NodeKind::Concept, "conceito");
    let (note_id, tag_id) = (world.brain.put_node(&note)?, world.brain.put_node(&tag)?);
    let concept_id = world.brain.put_node(&concept)?;
    world.brain.relate(ml, note_id, tag_id, Authorship::User)?;
    world.brain.relate(ml, note_id, tag_id, Authorship::User)?;
    world.brain.relate(ml, concept_id, note_id, Authorship::Llm)?;

    let found = world.brain.relations(&world.scope(ml), note_id)?;

    let neighbor = |node: &Node, authorship, outgoing| Neighbor {
        node: node.clone(),
        authorship,
        outgoing,
    };
    assert_eq!(
        found,
        [
            neighbor(&tag, Authorship::User, true),
            neighbor(&concept, Authorship::Llm, false)
        ]
    );
    assert_eq!(world.brain.relations(&world.scope(french), note_id)?, []);
    Ok(())
}

pub fn relacao_so_liga_itens_do_mesmo_espaco<B: GraphRepository, S: SpaceRepository>(
    world: &BrainWorld<B, S>,
) -> Graphed {
    let (ml, french) = (world.study("ML"), world.study("Francês"));
    world.link(ml, french);
    let here = world.brain.put_node(&node(world, ml, NodeKind::Note, "aqui"))?;
    let there = world.brain.put_node(&node(world, french, NodeKind::Note, "lá"))?;

    for (space, from, to) in [(ml, here, there), (french, here, there), (ml, here, here)] {
        assert_eq!(
            world.brain.relate(space, from, to, Authorship::User),
            Err(GraphError::InvalidRelation)
        );
    }
    assert_eq!(world.brain.relations(&world.scope(ml), here)?, []);
    Ok(())
}

pub fn remover_item_apaga_suas_relacoes<B: GraphRepository, S: SpaceRepository>(world: &BrainWorld<B, S>) -> Graphed {
    let ml = world.study("ML");
    let note = world.brain.put_node(&node(world, ml, NodeKind::Note, "nota"))?;
    let tag = world.brain.put_node(&node(world, ml, NodeKind::Tag, "tag"))?;
    world.brain.relate(ml, note, tag, Authorship::User)?;

    world.brain.remove_node(ml, NodeKind::Note, "nota")?;
    world.brain.remove_node(ml, NodeKind::Note, "nota")?;

    assert_eq!(world.brain.relations(&world.scope(ml), tag)?, []);
    assert_eq!(world.brain.find_nodes(&world.scope(ml), NodeKind::Note, "nota")?, []);
    Ok(())
}
