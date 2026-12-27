use rusqlite::Connection;

pub(crate) fn text_table(space: i64) -> String {
    format!("chunk_fts_{space}")
}

pub(crate) fn vector_table(model: i64) -> String {
    format!("chunk_vec_{model}")
}

pub(crate) fn create_text_table(connection: &Connection, space: i64) -> rusqlite::Result<()> {
    connection.execute_batch(&format!(
        "CREATE VIRTUAL TABLE {} USING fts5(title, body, content='', contentless_delete=1, \
         tokenize='unicode61 remove_diacritics 2')",
        text_table(space)
    ))
}

pub(crate) fn create_vector_table(connection: &Connection, model: i64, dimensions: i64) -> rusqlite::Result<()> {
    connection.execute_batch(&format!(
        "CREATE VIRTUAL TABLE {} USING vec0(chunk integer primary key, space_id text partition key, \
         embedding float[{dimensions}] distance_metric=cosine)",
        vector_table(model)
    ))
}
