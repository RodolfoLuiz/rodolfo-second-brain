use brain::{
    Authorship, Chunk, ChunkIndex, GraphError, GraphRepository, Hit, IndexError, Model, ModelName, Neighbor, Node,
    NodeKind, SpaceHits, terms,
};
use kernel::{ChunkId, NodeId, SourceRef, SpaceId};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use spaces::SearchScope;

use crate::Database;
use crate::index_tables::{create_text_table, create_vector_table, text_table, vector_table};
use crate::values::{invalid, parsed};

const COLUMNS: &str = "chunk.id, chunk.space_id, chunk.source, chunk.content_sha256, chunk.title, chunk.headings, \
                       chunk.body";
const MAX_NEIGHBOURS: usize = 4096;
const MAX_DIMENSIONS: usize = 8192;

#[derive(Debug, Clone)]
pub struct SqliteBrain {
    database: Database,
}

fn storage(error: rusqlite::Error) -> IndexError {
    IndexError::Storage(error.to_string())
}

fn unreadable(error: rusqlite::Error) -> GraphError {
    GraphError::Storage(error.to_string())
}

fn joined(headings: &[String]) -> String {
    headings.join("\n")
}

fn read_chunk(row: &Row<'_>) -> rusqlite::Result<Chunk> {
    let headings: String = row.get(5)?;
    Ok(Chunk {
        id: parsed(row, 0)?,
        space: parsed(row, 1)?,
        source: parsed(row, 2)?,
        hash: parsed(row, 3)?,
        title: row.get(4)?,
        headings: headings
            .split('\n')
            .filter(|one| !one.is_empty())
            .map(str::to_owned)
            .collect(),
        body: row.get(6)?,
    })
}

fn space_number(connection: &Connection, space: SpaceId) -> rusqlite::Result<Option<i64>> {
    let sql = "SELECT n FROM chunk_space WHERE space_id = ?1";
    connection
        .query_row(sql, [space.to_string()], |row| row.get(0))
        .optional()
}

fn ensure_space(transaction: &Transaction<'_>, space: SpaceId) -> rusqlite::Result<i64> {
    if let Some(number) = space_number(transaction, space)? {
        return Ok(number);
    }
    transaction.execute("INSERT INTO chunk_space (space_id) VALUES (?1)", [space.to_string()])?;
    let number = transaction.last_insert_rowid();
    create_text_table(transaction, number)?;
    Ok(number)
}

fn model(connection: &Connection, name: &ModelName) -> Result<(i64, usize), IndexError> {
    let sql = "SELECT n, dimensions FROM embedding_model WHERE name = ?1";
    let found = connection.query_row(sql, [&name.0], |row| Ok((row.get(0)?, count(row, 1)?)));
    found.optional().map_err(storage)?.ok_or(IndexError::UnknownModel)
}

fn count(row: &Row<'_>, column: usize) -> rusqlite::Result<usize> {
    usize::try_from(row.get::<_, i64>(column)?).map_err(|_| invalid(column))
}

fn model_numbers(connection: &Connection) -> rusqlite::Result<Vec<i64>> {
    let mut statement = connection.prepare("SELECT n FROM embedding_model")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    rows.collect()
}

fn drop_vectors(connection: &Connection, chunk: i64) -> rusqlite::Result<()> {
    for number in model_numbers(connection)? {
        let sql = format!("DELETE FROM {} WHERE chunk = ?1", vector_table(number));
        connection.execute(&sql, [chunk])?;
    }
    Ok(())
}

fn index_text(connection: &Connection, space: i64, number: i64, chunk: &Chunk) -> rusqlite::Result<()> {
    let table = text_table(space);
    connection.execute(&format!("DELETE FROM {table} WHERE rowid = ?1"), [number])?;
    let title = format!("{}\n{}", chunk.title, joined(&chunk.headings));
    let sql = format!("INSERT INTO {table} (rowid, title, body) VALUES (?1, ?2, ?3)");
    connection.execute(&sql, params![number, title, chunk.body])?;
    Ok(())
}

fn drop_chunk(connection: &Connection, space: i64, number: i64) -> rusqlite::Result<()> {
    let sql = format!("DELETE FROM {} WHERE rowid = ?1", text_table(space));
    connection.execute(&sql, [number])?;
    drop_vectors(connection, number)?;
    connection.execute("DELETE FROM chunk WHERE n = ?1", [number])?;
    Ok(())
}

// For whoever erases content for good, inside the same transaction.
pub(crate) fn drop_source(transaction: &Transaction<'_>, space: SpaceId, source: &SourceRef) -> rusqlite::Result<()> {
    replace_source(transaction, space, source, &[])
}

fn replace_source(
    transaction: &Transaction<'_>,
    space: SpaceId,
    source: &SourceRef,
    chunks: &[Chunk],
) -> rusqlite::Result<()> {
    if chunks.is_empty() && space_number(transaction, space)?.is_none() {
        return Ok(());
    }
    let owner = ensure_space(transaction, space)?;
    let sql = format!("SELECT {COLUMNS}, chunk.n FROM chunk WHERE space_id = ?1 AND source = ?2");
    let mut statement = transaction.prepare(&sql)?;
    let rows = statement.query_map([space.to_string(), source.to_string()], |row| {
        Ok((row.get::<_, i64>(7)?, read_chunk(row)?))
    })?;
    let old: Vec<(i64, Chunk)> = rows.collect::<rusqlite::Result<_>>()?;
    for (number, chunk) in &old {
        if !chunks.iter().any(|new| new.hash == chunk.hash) {
            drop_chunk(transaction, owner, *number)?;
        }
    }
    for (position, new) in chunks.iter().enumerate() {
        if chunks[..position].iter().any(|earlier| earlier.hash == new.hash) {
            continue;
        }
        match old.iter().find(|(_, chunk)| chunk.hash == new.hash) {
            Some((number, chunk)) if (&chunk.title, &chunk.headings) != (&new.title, &new.headings) => {
                let sql = "UPDATE chunk SET title = ?2, headings = ?3, body = ?4 WHERE n = ?1";
                transaction.execute(sql, params![number, new.title, joined(&new.headings), new.body])?;
                index_text(transaction, owner, *number, new)?;
                drop_vectors(transaction, *number)?;
            }
            Some(_) => {}
            None => {
                transaction.execute(
                    "INSERT INTO chunk (id, space_id, source, content_sha256, title, headings, body) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        new.id.to_string(),
                        space.to_string(),
                        source.to_string(),
                        new.hash.to_string(),
                        new.title,
                        joined(&new.headings),
                        new.body
                    ],
                )?;
                index_text(transaction, owner, transaction.last_insert_rowid(), new)?;
            }
        }
    }
    Ok(())
}

fn blob(vector: &[f32], dimensions: usize) -> Result<Vec<u8>, IndexError> {
    let finite = vector.iter().all(|value| value.is_finite());
    let zero = vector.iter().all(|value| *value == 0.0);
    if vector.len() != dimensions || !finite || zero {
        return Err(IndexError::InvalidVector);
    }
    Ok(vector.iter().flat_map(|value| value.to_le_bytes()).collect())
}

fn without_vector(number: i64) -> String {
    format!("chunk.n NOT IN (SELECT chunk FROM {})", vector_table(number))
}

fn hits(connection: &Connection, sql: &str, params: impl rusqlite::Params) -> rusqlite::Result<Vec<Hit>> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(params, |row| {
        Ok(Hit {
            chunk: parsed(row, 0)?,
            score: row.get(1)?,
        })
    })?;
    rows.collect()
}

impl SqliteBrain {
    pub(crate) fn new(database: Database) -> Self {
        Self { database }
    }

    fn write<T>(&self, change: impl FnOnce(&Transaction<'_>) -> Result<T, IndexError>) -> Result<T, IndexError> {
        let mut connection = self.database.connection();
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        let value = change(&transaction)?;
        transaction.commit().map_err(storage)?;
        Ok(value)
    }
}

impl ChunkIndex for SqliteBrain {
    fn replace(&self, space: SpaceId, source: &SourceRef, chunks: &[Chunk]) -> Result<(), IndexError> {
        if chunks
            .iter()
            .any(|chunk| chunk.space != space || chunk.source != *source)
        {
            return Err(IndexError::WrongOwner);
        }
        self.write(|transaction| replace_source(transaction, space, source, chunks).map_err(storage))
    }

    fn remove(&self, space: SpaceId, source: &SourceRef) -> Result<(), IndexError> {
        self.replace(space, source, &[])
    }

    fn sources(&self, space: SpaceId) -> Result<Vec<SourceRef>, IndexError> {
        let connection = self.database.connection();
        let sql = "SELECT DISTINCT source FROM chunk WHERE space_id = ?1 ORDER BY source";
        let mut statement = connection.prepare(sql).map_err(storage)?;
        let rows = statement.query_map([space.to_string()], |row| parsed(row, 0));
        rows.map_err(storage)?.collect::<rusqlite::Result<_>>().map_err(storage)
    }

    fn chunks(&self, scope: &SearchScope, ids: &[ChunkId]) -> Result<Vec<Chunk>, IndexError> {
        let connection = self.database.connection();
        let sql = format!("SELECT {COLUMNS} FROM chunk WHERE id = ?1");
        let mut statement = connection.prepare(&sql).map_err(storage)?;
        let mut found = Vec::new();
        for id in ids {
            let chunk = statement.query_row([id.to_string()], read_chunk).optional();
            found.extend(chunk.map_err(storage)?.filter(|chunk| scope.contains(chunk.space)));
        }
        Ok(found)
    }

    fn search_text(&self, scope: &SearchScope, question: &str, limit: usize) -> Result<Vec<SpaceHits>, IndexError> {
        let quoted: Vec<String> = terms(question)
            .iter()
            .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
            .collect();
        let query = quoted.join(" OR ");
        let connection = self.database.connection();
        let mut lists = Vec::new();
        for space in scope.spaces() {
            let number = space_number(&connection, space).map_err(storage)?;
            let found = match number.filter(|_| !query.is_empty()) {
                Some(number) => {
                    let table = text_table(number);
                    let sql = format!(
                        "SELECT chunk.id, -bm25({table}) FROM {table} JOIN chunk ON chunk.n = {table}.rowid \
                         WHERE {table} MATCH ?1 AND chunk.space_id = ?2 ORDER BY bm25({table}), chunk.id LIMIT ?3"
                    );
                    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
                    hits(&connection, &sql, params![query, space.to_string(), limit]).map_err(storage)?
                }
                None => Vec::new(),
            };
            lists.push(SpaceHits { space, hits: found });
        }
        Ok(lists)
    }

    fn register_model(&self, new: &Model) -> Result<(), IndexError> {
        if !(1..=MAX_DIMENSIONS).contains(&new.dimensions) {
            return Err(IndexError::InvalidVector);
        }
        let dimensions = i64::try_from(new.dimensions).map_err(|_| IndexError::InvalidVector)?;
        self.write(|transaction| match model(transaction, &new.name) {
            Ok((_, known)) if known == new.dimensions => Ok(()),
            Ok(_) => Err(IndexError::ModelMismatch),
            Err(IndexError::UnknownModel) => {
                let sql = "INSERT INTO embedding_model (name, dimensions) VALUES (?1, ?2)";
                transaction
                    .execute(sql, params![new.name.0, dimensions])
                    .map_err(storage)?;
                create_vector_table(transaction, transaction.last_insert_rowid(), dimensions).map_err(storage)
            }
            Err(error) => Err(error),
        })
    }

    fn missing_vectors(&self, space: SpaceId, name: &ModelName, limit: usize) -> Result<Vec<Chunk>, IndexError> {
        let connection = self.database.connection();
        let (number, _) = model(&connection, name)?;
        let sql = format!(
            "SELECT {COLUMNS} FROM chunk WHERE space_id = ?1 AND {} ORDER BY chunk.id LIMIT ?2",
            without_vector(number)
        );
        let mut statement = connection.prepare(&sql).map_err(storage)?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = statement.query_map(params![space.to_string(), limit], read_chunk);
        rows.map_err(storage)?.collect::<rusqlite::Result<_>>().map_err(storage)
    }

    fn store_vectors(&self, space: SpaceId, name: &ModelName, vectors: &[(Chunk, Vec<f32>)]) -> Result<(), IndexError> {
        self.write(|transaction| {
            let (number, dimensions) = model(transaction, name)?;
            let table = vector_table(number);
            for (computed, vector) in vectors {
                let bytes = blob(vector, dimensions)?;
                let sql = format!("SELECT {COLUMNS}, chunk.n FROM chunk WHERE id = ?1");
                let held = transaction.query_row(&sql, [computed.id.to_string()], |row| {
                    Ok((row.get::<_, i64>(7)?, read_chunk(row)?))
                });
                let Some((chunk, held)) = held.optional().map_err(storage)? else {
                    continue;
                };
                if held.space != space {
                    return Err(IndexError::WrongOwner);
                }
                if (&held.title, &held.headings, &held.body) != (&computed.title, &computed.headings, &computed.body) {
                    continue;
                }
                let owner = space.to_string();
                let sql = format!("DELETE FROM {table} WHERE chunk = ?1");
                transaction.execute(&sql, [chunk]).map_err(storage)?;
                let sql = format!("INSERT INTO {table} (chunk, space_id, embedding) VALUES (?1, ?2, ?3)");
                transaction
                    .execute(&sql, params![chunk, owner, bytes])
                    .map_err(storage)?;
            }
            Ok(())
        })
    }

    fn activate_model(&self, name: &ModelName) -> Result<(), IndexError> {
        self.write(|transaction| {
            let (number, _) = model(transaction, name)?;
            let sql = format!("SELECT count(*) FROM chunk WHERE {}", without_vector(number));
            let missing = transaction.query_row(&sql, [], |row| count(row, 0)).map_err(storage)?;
            if missing > 0 {
                return Err(IndexError::Incomplete { missing });
            }
            transaction
                .execute("UPDATE embedding_model SET active = 0 WHERE active = 1", [])
                .map_err(storage)?;
            transaction
                .execute("UPDATE embedding_model SET active = 1 WHERE n = ?1", [number])
                .map_err(storage)?;
            Ok(())
        })
    }

    fn active_model(&self) -> Result<Option<Model>, IndexError> {
        let sql = "SELECT name, dimensions FROM embedding_model WHERE active = 1";
        let found = self.database.connection().query_row(sql, [], |row| {
            Ok(Model {
                name: ModelName(row.get(0)?),
                dimensions: count(row, 1)?,
            })
        });
        found.optional().map_err(storage)
    }

    fn search_vectors(
        &self,
        scope: &SearchScope,
        name: &ModelName,
        vector: &[f32],
        limit: usize,
    ) -> Result<Vec<SpaceHits>, IndexError> {
        let connection = self.database.connection();
        let (number, dimensions) = model(&connection, name)?;
        let bytes = blob(vector, dimensions)?;
        let neighbours = i64::try_from(limit.min(MAX_NEIGHBOURS)).unwrap_or_default();
        let sql = format!(
            "SELECT chunk.id, 1.0 - near.distance FROM (SELECT chunk, distance FROM {} \
             WHERE embedding MATCH ?1 AND k = ?2 AND space_id = ?3) AS near \
             JOIN chunk ON chunk.n = near.chunk ORDER BY near.distance, chunk.id",
            vector_table(number)
        );
        let mut lists = Vec::new();
        for space in scope.spaces() {
            let found = match neighbours {
                0 => Vec::new(),
                _ => hits(&connection, &sql, params![bytes, neighbours, space.to_string()]).map_err(storage)?,
            };
            lists.push(SpaceHits { space, hits: found });
        }
        Ok(lists)
    }
}

const KINDS: [(NodeKind, &str); 7] = [
    (NodeKind::Note, "note"),
    (NodeKind::Excerpt, "excerpt"),
    (NodeKind::Book, "book"),
    (NodeKind::Class, "class"),
    (NodeKind::Repository, "repository"),
    (NodeKind::Tag, "tag"),
    (NodeKind::Concept, "concept"),
];

fn kind_text(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Note => "note",
        NodeKind::Excerpt => "excerpt",
        NodeKind::Book => "book",
        NodeKind::Class => "class",
        NodeKind::Repository => "repository",
        NodeKind::Tag => "tag",
        NodeKind::Concept => "concept",
    }
}

fn authorship_text(authorship: Authorship) -> &'static str {
    match authorship {
        Authorship::User => "user",
        Authorship::Llm => "llm",
    }
}

fn read_node(row: &Row<'_>) -> rusqlite::Result<Node> {
    let kind: String = row.get(2)?;
    let kind = KINDS.into_iter().find(|(_, text)| *text == kind);
    Ok(Node {
        id: parsed(row, 0)?,
        space: parsed(row, 1)?,
        kind: kind.ok_or_else(|| invalid(2))?.0,
        key: row.get(3)?,
        label: row.get(4)?,
    })
}

const NODE_COLUMNS: &str = "node.id, node.space_id, node.kind, node.key, node.label";

impl GraphRepository for SqliteBrain {
    fn put_node(&self, node: &Node) -> Result<NodeId, GraphError> {
        let sql = "INSERT INTO graph_node (id, space_id, kind, key, label) VALUES (?1, ?2, ?3, ?4, ?5) \
                   ON CONFLICT (space_id, kind, key) DO UPDATE SET label = excluded.label RETURNING id";
        let values = params![
            node.id.to_string(),
            node.space.to_string(),
            kind_text(node.kind),
            node.key,
            node.label
        ];
        let connection = self.database.connection();
        connection
            .query_row(sql, values, |row| parsed(row, 0))
            .map_err(unreadable)
    }

    fn relate(&self, space: SpaceId, from: NodeId, to: NodeId, authorship: Authorship) -> Result<(), GraphError> {
        let connection = self.database.connection();
        let sql = "SELECT count(*) FROM graph_node WHERE space_id = ?1 AND id IN (?2, ?3)";
        let values = [space.to_string(), from.to_string(), to.to_string()];
        let owned: i64 = connection
            .query_row(sql, values, |row| row.get(0))
            .map_err(unreadable)?;
        if from == to || owned != 2 {
            return Err(GraphError::InvalidRelation);
        }
        let sql = "INSERT INTO graph_edge (space_id, from_id, to_id, authorship) VALUES (?1, ?2, ?3, ?4) \
                   ON CONFLICT DO NOTHING";
        let values = [
            space.to_string(),
            from.to_string(),
            to.to_string(),
            authorship_text(authorship).to_owned(),
        ];
        connection.execute(sql, values).map_err(unreadable)?;
        Ok(())
    }

    fn remove_node(&self, space: SpaceId, kind: NodeKind, key: &str) -> Result<(), GraphError> {
        let sql = "DELETE FROM graph_node WHERE space_id = ?1 AND kind = ?2 AND key = ?3";
        let values = params![space.to_string(), kind_text(kind), key];
        self.database.connection().execute(sql, values).map_err(unreadable)?;
        Ok(())
    }

    fn find_nodes(&self, scope: &SearchScope, kind: NodeKind, key: &str) -> Result<Vec<Node>, GraphError> {
        let connection = self.database.connection();
        let sql =
            format!("SELECT {NODE_COLUMNS} FROM graph_node AS node WHERE space_id = ?1 AND kind = ?2 AND key = ?3");
        let mut found = Vec::new();
        for space in scope.spaces() {
            let values = params![space.to_string(), kind_text(kind), key];
            let node = connection.query_row(&sql, values, read_node).optional();
            found.extend(node.map_err(unreadable)?);
        }
        Ok(found)
    }

    fn relations(&self, scope: &SearchScope, node: NodeId) -> Result<Vec<Neighbor>, GraphError> {
        let connection = self.database.connection();
        let sql = format!(
            "SELECT {NODE_COLUMNS}, edge.authorship, edge.from_id = ?1 FROM graph_edge AS edge \
             JOIN graph_node AS node ON node.id = iif(edge.from_id = ?1, edge.to_id, edge.from_id) \
             WHERE edge.from_id = ?1 OR edge.to_id = ?1"
        );
        let mut statement = connection.prepare(&sql).map_err(unreadable)?;
        let rows = statement.query_map([node.to_string()], |row| {
            let authorship: String = row.get(5)?;
            Ok(Neighbor {
                node: read_node(row)?,
                authorship: match authorship.as_str() {
                    "user" => Authorship::User,
                    "llm" => Authorship::Llm,
                    _ => return Err(invalid(5)),
                },
                outgoing: row.get(6)?,
            })
        });
        let mut found: Vec<Neighbor> = rows
            .map_err(unreadable)?
            .collect::<rusqlite::Result<_>>()
            .map_err(unreadable)?;
        found.retain(|neighbor| scope.contains(neighbor.node.space));
        found.sort_by_key(|neighbor| (neighbor.node.kind, neighbor.node.key.clone(), neighbor.authorship));
        Ok(found)
    }
}
