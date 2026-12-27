use kernel::{NodeId, SpaceId};
use spaces::SearchScope;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NodeKind {
    Note,
    Excerpt,
    Book,
    Class,
    Repository,
    Tag,
    Concept,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Authorship {
    User,
    Llm,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: NodeId,
    pub space: SpaceId,
    pub kind: NodeKind,
    pub key: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Neighbor {
    pub node: Node,
    pub authorship: Authorship,
    pub outgoing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GraphError {
    #[error("uma relação liga dois itens diferentes do mesmo espaço")]
    InvalidRelation,
    #[error("falha no grafo do brain: {0}")]
    Storage(String),
}

pub trait GraphRepository: Send + Sync {
    fn put_node(&self, node: &Node) -> Result<NodeId, GraphError>;
    fn relate(&self, space: SpaceId, from: NodeId, to: NodeId, authorship: Authorship) -> Result<(), GraphError>;
    fn remove_node(&self, space: SpaceId, kind: NodeKind, key: &str) -> Result<(), GraphError>;
    fn find_nodes(&self, scope: &SearchScope, kind: NodeKind, key: &str) -> Result<Vec<Node>, GraphError>;
    fn relations(&self, scope: &SearchScope, node: NodeId) -> Result<Vec<Neighbor>, GraphError>;
}
