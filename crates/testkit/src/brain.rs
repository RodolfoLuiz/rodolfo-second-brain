use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use brain::{
    Authorship, Chunk, ChunkIndex, GraphError, GraphRepository, Hit, IndexError, Model, ModelName, Neighbor, Node,
    NodeKind, SpaceHits, terms,
};
use kernel::{ChunkId, NodeId, SourceRef, SpaceId};
use spaces::SearchScope;

#[derive(Debug, Default)]
struct State {
    chunks: BTreeMap<ChunkId, Chunk>,
    models: BTreeMap<ModelName, usize>,
    active: Option<ModelName>,
    vectors: HashMap<(ModelName, ChunkId), Vec<f32>>,
    nodes: Vec<Node>,
    edges: Vec<(NodeId, NodeId, Authorship)>,
}

impl State {
    fn dimensions(&self, model: &ModelName) -> Result<usize, IndexError> {
        self.models.get(model).copied().ok_or(IndexError::UnknownModel)
    }

    fn missing(&self, model: &ModelName) -> impl Iterator<Item = &Chunk> {
        let model = model.clone();
        self.chunks
            .values()
            .filter(move |chunk| !self.vectors.contains_key(&(model.clone(), chunk.id)))
    }

    fn drop_chunk(&mut self, id: ChunkId) {
        self.chunks.remove(&id);
        self.vectors.retain(|(_, chunk), _| *chunk != id);
    }

    fn ranked(&self, scope: &SearchScope, limit: usize, score: impl Fn(&Chunk) -> Option<f64>) -> Vec<SpaceHits> {
        scope
            .spaces()
            .map(|space| {
                let mut hits: Vec<Hit> = self
                    .chunks
                    .values()
                    .filter(|chunk| chunk.space == space)
                    .filter_map(|chunk| score(chunk).map(|score| Hit { chunk: chunk.id, score }))
                    .collect();
                hits.sort_by(|one, other| other.score.total_cmp(&one.score));
                hits.truncate(limit);
                SpaceHits { space, hits }
            })
            .collect()
    }
}

fn words(text: &str) -> Vec<String> {
    let folded: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'î' | 'ï' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect();
    let split = folded.split(|c: char| !c.is_alphanumeric());
    split.filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

fn phrase(text: &[String], wanted: &[String]) -> bool {
    !wanted.is_empty() && text.windows(wanted.len()).any(|window| window == wanted)
}

fn cosine(one: &[f32], other: &[f32]) -> f64 {
    let dot = |a: &[f32], b: &[f32]| -> f64 { a.iter().zip(b).map(|(x, y)| f64::from(*x) * f64::from(*y)).sum() };
    dot(one, other) / (dot(one, one).sqrt() * dot(other, other).sqrt())
}

fn usable(vector: &[f32], dimensions: usize) -> Result<(), IndexError> {
    let finite = vector.iter().all(|value| value.is_finite());
    let zero = vector.iter().all(|value| *value == 0.0);
    (vector.len() == dimensions && finite && !zero)
        .then_some(())
        .ok_or(IndexError::InvalidVector)
}

#[derive(Debug, Clone, Default)]
pub struct InMemoryBrain {
    state: Arc<Mutex<State>>,
}

impl InMemoryBrain {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ChunkIndex for InMemoryBrain {
    fn replace(&self, space: SpaceId, source: &SourceRef, chunks: &[Chunk]) -> Result<(), IndexError> {
        if chunks
            .iter()
            .any(|chunk| chunk.space != space || chunk.source != *source)
        {
            return Err(IndexError::WrongOwner);
        }
        let mut state = self.lock();
        let old: Vec<Chunk> = state
            .chunks
            .values()
            .filter(|chunk| chunk.space == space && chunk.source == *source)
            .cloned()
            .collect();
        for chunk in &old {
            if !chunks.iter().any(|new| new.hash == chunk.hash) {
                state.drop_chunk(chunk.id);
            }
        }
        for (position, new) in chunks.iter().enumerate() {
            if chunks[..position].iter().any(|earlier| earlier.hash == new.hash) {
                continue;
            }
            let mut kept = new.clone();
            if let Some(old) = old.iter().find(|chunk| chunk.hash == new.hash) {
                kept.id = old.id;
                if (&old.title, &old.headings) != (&new.title, &new.headings) {
                    state.vectors.retain(|(_, chunk), _| *chunk != old.id);
                }
            }
            state.chunks.insert(kept.id, kept);
        }
        Ok(())
    }

    fn remove(&self, space: SpaceId, source: &SourceRef) -> Result<(), IndexError> {
        self.replace(space, source, &[])
    }

    fn sources(&self, space: SpaceId) -> Result<Vec<SourceRef>, IndexError> {
        let state = self.lock();
        let mut sources: Vec<SourceRef> = state
            .chunks
            .values()
            .filter(|chunk| chunk.space == space)
            .map(|chunk| chunk.source.clone())
            .collect();
        sources.sort_by_key(ToString::to_string);
        sources.dedup();
        Ok(sources)
    }

    fn chunks(&self, scope: &SearchScope, ids: &[ChunkId]) -> Result<Vec<Chunk>, IndexError> {
        let state = self.lock();
        Ok(ids
            .iter()
            .filter_map(|id| state.chunks.get(id))
            .filter(|chunk| scope.contains(chunk.space))
            .cloned()
            .collect())
    }

    fn search_text(&self, scope: &SearchScope, question: &str, limit: usize) -> Result<Vec<SpaceHits>, IndexError> {
        let wanted: Vec<Vec<String>> = terms(question).iter().map(|term| words(term)).collect();
        Ok(self.lock().ranked(scope, limit, |chunk| {
            let text = words(&format!("{} {} {}", chunk.title, chunk.headings.join(" "), chunk.body));
            let matched = wanted.iter().filter(|term| phrase(&text, term)).count();
            (matched > 0).then_some(matched as f64)
        }))
    }

    fn register_model(&self, model: &Model) -> Result<(), IndexError> {
        let mut state = self.lock();
        let known = *state.models.entry(model.name.clone()).or_insert(model.dimensions);
        (known == model.dimensions)
            .then_some(())
            .ok_or(IndexError::ModelMismatch)
    }

    fn missing_vectors(&self, space: SpaceId, model: &ModelName, limit: usize) -> Result<Vec<Chunk>, IndexError> {
        let state = self.lock();
        state.dimensions(model)?;
        let missing = state.missing(model).filter(|chunk| chunk.space == space);
        Ok(missing.take(limit).cloned().collect())
    }

    fn store_vectors(
        &self,
        space: SpaceId,
        model: &ModelName,
        vectors: &[(Chunk, Vec<f32>)],
    ) -> Result<(), IndexError> {
        let mut state = self.lock();
        let dimensions = state.dimensions(model)?;
        for (chunk, vector) in vectors {
            usable(vector, dimensions)?;
            if state.chunks.get(&chunk.id).is_some_and(|held| held.space != space) {
                return Err(IndexError::WrongOwner);
            }
        }
        for (chunk, vector) in vectors {
            let unchanged = state.chunks.get(&chunk.id).is_some_and(|held| {
                (&held.title, &held.headings, &held.body) == (&chunk.title, &chunk.headings, &chunk.body)
            });
            if unchanged {
                state.vectors.insert((model.clone(), chunk.id), vector.clone());
            }
        }
        Ok(())
    }

    fn activate_model(&self, model: &ModelName) -> Result<(), IndexError> {
        let mut state = self.lock();
        state.dimensions(model)?;
        let missing = state.missing(model).count();
        if missing > 0 {
            return Err(IndexError::Incomplete { missing });
        }
        state.active = Some(model.clone());
        Ok(())
    }

    fn active_model(&self) -> Result<Option<Model>, IndexError> {
        let state = self.lock();
        Ok(state.active.as_ref().and_then(|name| {
            state.models.get(name).map(|dimensions| Model {
                name: name.clone(),
                dimensions: *dimensions,
            })
        }))
    }

    fn search_vectors(
        &self,
        scope: &SearchScope,
        model: &ModelName,
        vector: &[f32],
        limit: usize,
    ) -> Result<Vec<SpaceHits>, IndexError> {
        let state = self.lock();
        usable(vector, state.dimensions(model)?)?;
        Ok(state.ranked(scope, limit, |chunk| {
            let stored = state.vectors.get(&(model.clone(), chunk.id))?;
            Some(cosine(stored, vector))
        }))
    }
}

impl GraphRepository for InMemoryBrain {
    fn put_node(&self, node: &Node) -> Result<NodeId, GraphError> {
        let mut state = self.lock();
        let same = |known: &&mut Node| (known.space, known.kind, &known.key) == (node.space, node.kind, &node.key);
        if let Some(known) = state.nodes.iter_mut().find(same) {
            known.label.clone_from(&node.label);
            return Ok(known.id);
        }
        state.nodes.push(node.clone());
        Ok(node.id)
    }

    fn relate(&self, space: SpaceId, from: NodeId, to: NodeId, authorship: Authorship) -> Result<(), GraphError> {
        let mut state = self.lock();
        let owned = |id| state.nodes.iter().any(|node| node.id == id && node.space == space);
        if from == to || !owned(from) || !owned(to) {
            return Err(GraphError::InvalidRelation);
        }
        if !state.edges.contains(&(from, to, authorship)) {
            state.edges.push((from, to, authorship));
        }
        Ok(())
    }

    fn remove_node(&self, space: SpaceId, kind: NodeKind, key: &str) -> Result<(), GraphError> {
        let mut state = self.lock();
        let same = |node: &Node| (node.space, node.kind, node.key.as_str()) == (space, kind, key);
        if let Some(id) = state.nodes.iter().find(|node| same(node)).map(|node| node.id) {
            state.nodes.retain(|node| node.id != id);
            state.edges.retain(|(from, to, _)| *from != id && *to != id);
        }
        Ok(())
    }

    fn find_nodes(&self, scope: &SearchScope, kind: NodeKind, key: &str) -> Result<Vec<Node>, GraphError> {
        let state = self.lock();
        Ok(scope
            .spaces()
            .filter_map(|space| {
                let same = |node: &&Node| (node.space, node.kind, node.key.as_str()) == (space, kind, key);
                state.nodes.iter().find(same).cloned()
            })
            .collect())
    }

    fn relations(&self, scope: &SearchScope, node: NodeId) -> Result<Vec<Neighbor>, GraphError> {
        let state = self.lock();
        let visible = |id| {
            state
                .nodes
                .iter()
                .find(|node| node.id == id && scope.contains(node.space))
        };
        if visible(node).is_none() {
            return Ok(Vec::new());
        }
        let mut found: Vec<Neighbor> = state
            .edges
            .iter()
            .filter_map(|(from, to, authorship)| {
                let (other, outgoing) = match () {
                    () if *from == node => (*to, true),
                    () if *to == node => (*from, false),
                    () => return None,
                };
                visible(other).map(|other| Neighbor {
                    node: other.clone(),
                    authorship: *authorship,
                    outgoing,
                })
            })
            .collect();
        found.sort_by_key(|neighbor| (neighbor.node.kind, neighbor.node.key.clone(), neighbor.authorship));
        Ok(found)
    }
}
