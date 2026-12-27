CREATE TABLE calendar_source (
    id TEXT PRIMARY KEY CHECK (length(id) > 0),
    cursor TEXT,
    window_until INTEGER
) STRICT, WITHOUT ROWID;

CREATE TABLE class_rule (
    space_id TEXT NOT NULL REFERENCES space (id),
    prefix TEXT NOT NULL CHECK (length(prefix) > 0),
    PRIMARY KEY (space_id, prefix)
) STRICT, WITHOUT ROWID;

CREATE TABLE class_event (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    calendar_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    title TEXT NOT NULL,
    starts_at INTEGER NOT NULL,
    ends_at INTEGER NOT NULL,
    all_day INTEGER NOT NULL CHECK (all_day IN (0, 1)),
    removed INTEGER NOT NULL CHECK (removed IN (0, 1)),
    chosen_space_id TEXT REFERENCES space (id),
    note_id TEXT,
    note_space_id TEXT,
    -- No reference to the note: the reservation is written before the note exists.
    reserved_note_id TEXT,
    reserved_space_id TEXT REFERENCES space (id),
    UNIQUE (calendar_id, event_id),
    CHECK ((note_id IS NULL) = (note_space_id IS NULL)),
    CHECK ((reserved_note_id IS NULL) = (reserved_space_id IS NULL)),
    FOREIGN KEY (note_id, note_space_id) REFERENCES note (id, space_id) ON DELETE SET NULL
) STRICT, WITHOUT ROWID;

CREATE INDEX class_event_by_note ON class_event (note_id);

CREATE TRIGGER class_rule_insert_needs_study
BEFORE INSERT ON class_rule
WHEN NOT EXISTS (SELECT 1 FROM space WHERE id = NEW.space_id AND kind = 'study')
BEGIN
    SELECT RAISE(ABORT, 'only a study has class rules');
END;

CREATE TRIGGER class_rule_update_needs_study
BEFORE UPDATE OF space_id ON class_rule
WHEN NOT EXISTS (SELECT 1 FROM space WHERE id = NEW.space_id AND kind = 'study')
BEGIN
    SELECT RAISE(ABORT, 'only a study has class rules');
END;
