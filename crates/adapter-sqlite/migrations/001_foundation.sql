CREATE TABLE space (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    kind TEXT NOT NULL CHECK (kind IN ('study', 'project')),
    name TEXT NOT NULL CHECK (length(name) > 0),
    name_key TEXT NOT NULL CHECK (length(name_key) > 0),
    archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1))
) STRICT, WITHOUT ROWID;

CREATE UNIQUE INDEX space_active_name ON space (kind, name_key) WHERE archived = 0;

CREATE TABLE space_link (
    low_id TEXT NOT NULL REFERENCES space (id),
    high_id TEXT NOT NULL REFERENCES space (id),
    PRIMARY KEY (low_id, high_id),
    CHECK (low_id < high_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX space_link_by_high ON space_link (high_id);

CREATE TABLE note (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    space_id TEXT NOT NULL REFERENCES space (id),
    title TEXT NOT NULL,
    title_key TEXT NOT NULL,
    body TEXT NOT NULL,
    author TEXT NOT NULL CHECK (author IN ('user', 'tool')),
    edited_by_user INTEGER NOT NULL CHECK (edited_by_user IN (0, 1)),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted_at INTEGER,
    revision INTEGER NOT NULL CHECK (revision >= 1),
    UNIQUE (id, space_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX note_by_title ON note (space_id, title_key);

CREATE TABLE note_link (
    source_note_id TEXT NOT NULL,
    space_id TEXT NOT NULL,
    target_title TEXT NOT NULL CHECK (length(target_title) > 0),
    target_title_key TEXT NOT NULL CHECK (length(target_title_key) > 0),
    target_note_id TEXT,
    target_space_id TEXT,
    PRIMARY KEY (source_note_id, target_title_key),
    FOREIGN KEY (source_note_id, space_id) REFERENCES note (id, space_id) ON DELETE CASCADE,
    FOREIGN KEY (target_note_id, target_space_id) REFERENCES note (id, space_id) ON DELETE SET NULL,
    CHECK ((target_note_id IS NULL) = (target_space_id IS NULL))
) STRICT, WITHOUT ROWID;

CREATE INDEX note_link_by_target ON note_link (target_note_id, target_space_id);
CREATE INDEX note_link_by_title ON note_link (space_id, target_title_key);

CREATE TRIGGER note_link_insert_needs_space_link
BEFORE INSERT ON note_link
WHEN NEW.target_space_id <> NEW.space_id
    AND NOT EXISTS (
        SELECT 1 FROM space_link
        WHERE low_id = min(NEW.space_id, NEW.target_space_id)
            AND high_id = max(NEW.space_id, NEW.target_space_id)
    )
BEGIN
    SELECT RAISE(ABORT, 'note link crosses unlinked spaces');
END;

CREATE TRIGGER note_link_update_needs_space_link
BEFORE UPDATE OF space_id, target_space_id ON note_link
WHEN NEW.target_space_id <> NEW.space_id
    AND NOT EXISTS (
        SELECT 1 FROM space_link
        WHERE low_id = min(NEW.space_id, NEW.target_space_id)
            AND high_id = max(NEW.space_id, NEW.target_space_id)
    )
BEGIN
    SELECT RAISE(ABORT, 'note link crosses unlinked spaces');
END;

CREATE TABLE note_tag (
    note_id TEXT NOT NULL,
    space_id TEXT NOT NULL,
    tag TEXT NOT NULL CHECK (length(tag) > 0),
    tag_key TEXT NOT NULL CHECK (length(tag_key) > 0),
    PRIMARY KEY (note_id, tag_key),
    FOREIGN KEY (note_id, space_id) REFERENCES note (id, space_id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;

CREATE INDEX note_tag_by_key ON note_tag (space_id, tag_key);

CREATE TABLE note_template (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    space_id TEXT NOT NULL REFERENCES space (id),
    name TEXT NOT NULL CHECK (length(name) > 0),
    name_key TEXT NOT NULL CHECK (length(name_key) > 0),
    body TEXT NOT NULL,
    UNIQUE (space_id, name_key)
) STRICT, WITHOUT ROWID;

CREATE TABLE attachment (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    space_id TEXT NOT NULL,
    note_id TEXT NOT NULL,
    sha256 TEXT NOT NULL CHECK (length(sha256) = 64),
    media_type TEXT NOT NULL,
    file_name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (note_id, sha256),
    FOREIGN KEY (note_id, space_id) REFERENCES note (id, space_id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;

CREATE INDEX attachment_by_hash ON attachment (space_id, sha256);

CREATE TABLE setting (
    key TEXT PRIMARY KEY CHECK (length(key) > 0),
    value TEXT NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TRIGGER note_space_is_fixed
BEFORE UPDATE OF space_id ON note
WHEN NEW.space_id <> OLD.space_id
BEGIN
    SELECT RAISE(ABORT, 'a note cannot change space');
END;

CREATE TRIGGER note_template_space_is_fixed
BEFORE UPDATE OF space_id ON note_template
WHEN NEW.space_id <> OLD.space_id
BEGIN
    SELECT RAISE(ABORT, 'a note template cannot change space');
END;
