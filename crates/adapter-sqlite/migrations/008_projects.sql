CREATE TABLE project_note (
    note_id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL,
    category TEXT NOT NULL CHECK (category IN ('todo', 'done', 'architecture', 'pending', 'general')),
    done_at INTEGER,
    content_sha256 TEXT CHECK (length(content_sha256) = 64),
    recorded_at INTEGER,
    CHECK ((category = 'done') = (done_at IS NOT NULL)),
    CHECK ((content_sha256 IS NULL) = (recorded_at IS NULL)),
    FOREIGN KEY (note_id, space_id) REFERENCES note (id, space_id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;

CREATE INDEX project_note_by_space ON project_note (space_id);

CREATE TABLE project_repo (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    space_id TEXT NOT NULL REFERENCES space (id),
    folder TEXT CHECK (length(folder) > 0),
    remote TEXT CHECK (length(remote) > 0),
    CHECK (folder IS NOT NULL OR remote IS NOT NULL)
) STRICT, WITHOUT ROWID;

CREATE INDEX project_repo_by_space ON project_repo (space_id, id);

CREATE TRIGGER project_note_insert_needs_project
BEFORE INSERT ON project_note
WHEN NOT EXISTS (SELECT 1 FROM space WHERE id = NEW.space_id AND kind = 'project')
BEGIN
    SELECT RAISE(ABORT, 'only a project has note types');
END;

CREATE TRIGGER project_note_update_needs_project
BEFORE UPDATE OF space_id ON project_note
WHEN NOT EXISTS (SELECT 1 FROM space WHERE id = NEW.space_id AND kind = 'project')
BEGIN
    SELECT RAISE(ABORT, 'only a project has note types');
END;

CREATE TRIGGER project_repo_insert_needs_project
BEFORE INSERT ON project_repo
WHEN NOT EXISTS (SELECT 1 FROM space WHERE id = NEW.space_id AND kind = 'project')
BEGIN
    SELECT RAISE(ABORT, 'only a project has repositories');
END;

CREATE TRIGGER project_repo_update_needs_project
BEFORE UPDATE OF space_id ON project_repo
WHEN NOT EXISTS (SELECT 1 FROM space WHERE id = NEW.space_id AND kind = 'project')
BEGIN
    SELECT RAISE(ABORT, 'only a project has repositories');
END;
