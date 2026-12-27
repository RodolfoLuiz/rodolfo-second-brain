CREATE TABLE chunk_space (
    n INTEGER PRIMARY KEY,
    space_id TEXT NOT NULL UNIQUE REFERENCES space (id)
) STRICT;

CREATE TABLE chunk (
    n INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE CHECK (length(id) = 36),
    space_id TEXT NOT NULL REFERENCES chunk_space (space_id),
    source TEXT NOT NULL CHECK (length(source) > 0),
    content_sha256 TEXT NOT NULL CHECK (length(content_sha256) = 64),
    title TEXT NOT NULL,
    headings TEXT NOT NULL,
    body TEXT NOT NULL,
    UNIQUE (space_id, source, content_sha256)
) STRICT;

CREATE TRIGGER chunk_space_is_fixed
BEFORE UPDATE OF space_id ON chunk
WHEN NEW.space_id <> OLD.space_id
BEGIN
    SELECT RAISE(ABORT, 'a chunk cannot change space');
END;

CREATE TABLE embedding_model (
    n INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE CHECK (length(name) > 0),
    dimensions INTEGER NOT NULL CHECK (dimensions BETWEEN 1 AND 8192),
    active INTEGER NOT NULL DEFAULT 0 CHECK (active IN (0, 1))
) STRICT;

CREATE UNIQUE INDEX embedding_model_active ON embedding_model (active) WHERE active = 1;

CREATE TABLE graph_node (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    space_id TEXT NOT NULL REFERENCES space (id),
    kind TEXT NOT NULL CHECK (kind IN ('note', 'excerpt', 'book', 'class', 'repository', 'tag', 'concept')),
    key TEXT NOT NULL CHECK (length(key) > 0),
    label TEXT NOT NULL,
    UNIQUE (space_id, kind, key),
    UNIQUE (id, space_id)
) STRICT, WITHOUT ROWID;

CREATE TABLE graph_edge (
    space_id TEXT NOT NULL,
    from_id TEXT NOT NULL,
    to_id TEXT NOT NULL,
    authorship TEXT NOT NULL CHECK (authorship IN ('user', 'llm')),
    PRIMARY KEY (from_id, to_id, authorship),
    FOREIGN KEY (from_id, space_id) REFERENCES graph_node (id, space_id) ON DELETE CASCADE,
    FOREIGN KEY (to_id, space_id) REFERENCES graph_node (id, space_id) ON DELETE CASCADE,
    CHECK (from_id <> to_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX graph_edge_by_target ON graph_edge (to_id, space_id);

CREATE TABLE eval_question (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    space_id TEXT NOT NULL REFERENCES space (id),
    language TEXT NOT NULL CHECK (language IN ('pt', 'en', 'fr')),
    question TEXT NOT NULL CHECK (length(question) > 0),
    expected TEXT NOT NULL CHECK (json_valid(expected)),
    created_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE INDEX eval_question_by_space ON eval_question (space_id);

CREATE TABLE eval_run (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    created_at INTEGER NOT NULL,
    configuration TEXT NOT NULL CHECK (json_valid(configuration)),
    metrics TEXT NOT NULL CHECK (json_valid(metrics))
) STRICT, WITHOUT ROWID;
