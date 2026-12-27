CREATE TABLE sync_run (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    space_id TEXT NOT NULL REFERENCES space (id),
    created_at INTEGER NOT NULL,
    UNIQUE (id, space_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX sync_run_by_space ON sync_run (space_id, created_at, id);

CREATE TABLE sync_item (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    run_id TEXT NOT NULL,
    space_id TEXT NOT NULL,
    position INTEGER NOT NULL CHECK (position >= 0),
    source TEXT NOT NULL CHECK (length(source) > 0),
    content_sha256 TEXT NOT NULL CHECK (length(content_sha256) = 64),
    UNIQUE (id, run_id, space_id),
    UNIQUE (run_id, source, content_sha256),
    UNIQUE (run_id, position),
    FOREIGN KEY (run_id, space_id) REFERENCES sync_run (id, space_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX sync_item_by_excerpt ON sync_item (space_id, source, content_sha256);

CREATE TABLE job (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    space_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    item_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('cards', 'concepts')),
    state TEXT NOT NULL CHECK (state IN ('pending', 'running', 'done', 'cancelled')),
    attempts INTEGER NOT NULL CHECK (attempts >= 0),
    lease_until INTEGER,
    failure TEXT CHECK (
        failure IN (
            'quota', 'timed_out', 'unavailable', 'not_authenticated', 'unknown_provider', 'invalid_response',
            'too_large', 'off_schema', 'failed', 'source_gone', 'interrupted'
        )
    ),
    updated_at INTEGER NOT NULL,
    UNIQUE (item_id, kind),
    FOREIGN KEY (item_id, run_id, space_id) REFERENCES sync_item (id, run_id, space_id),
    CHECK ((state = 'running') = (lease_until IS NOT NULL)),
    CHECK (state <> 'running' OR (attempts >= 1 AND failure IS NULL)),
    CHECK (state <> 'done' OR failure IS NULL)
) STRICT, WITHOUT ROWID;

CREATE INDEX job_by_run ON job (run_id, state);

CREATE TABLE card_draft (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    space_id TEXT NOT NULL REFERENCES space (id),
    state TEXT NOT NULL CHECK (state IN ('proposed', 'edited', 'approved', 'discarded')),
    kind TEXT NOT NULL CHECK (kind IN ('basic', 'reversible', 'cloze')),
    front TEXT NOT NULL CHECK (length(front) > 0),
    back TEXT,
    proposed_kind TEXT NOT NULL CHECK (proposed_kind IN ('basic', 'reversible', 'cloze')),
    proposed_front TEXT NOT NULL CHECK (length(proposed_front) > 0),
    proposed_back TEXT,
    source TEXT NOT NULL CHECK (length(source) > 0),
    content_sha256 TEXT CHECK (length(content_sha256) = 64),
    run_id TEXT,
    item_id TEXT,
    attempt INTEGER CHECK (attempt >= 1),
    card_id TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    revision INTEGER NOT NULL CHECK (revision >= 1),
    FOREIGN KEY (item_id, run_id, space_id) REFERENCES sync_item (id, run_id, space_id),
    FOREIGN KEY (card_id, space_id) REFERENCES card (id, space_id),
    CHECK ((kind = 'cloze') = (back IS NULL)),
    CHECK ((proposed_kind = 'cloze') = (proposed_back IS NULL)),
    CHECK ((item_id IS NULL) = (run_id IS NULL)),
    CHECK ((item_id IS NULL) = (attempt IS NULL)),
    CHECK ((state = 'approved') = (card_id IS NOT NULL))
) STRICT, WITHOUT ROWID;

CREATE INDEX card_draft_by_space ON card_draft (space_id, created_at, id);
CREATE INDEX card_draft_by_item ON card_draft (item_id);

CREATE TRIGGER sync_run_needs_study
BEFORE INSERT ON sync_run
WHEN (SELECT kind FROM space WHERE id = NEW.space_id) <> 'study'
BEGIN
    SELECT RAISE(ABORT, 'only studies are synced');
END;

CREATE TRIGGER sync_run_space_is_fixed
BEFORE UPDATE OF space_id ON sync_run
WHEN NEW.space_id <> OLD.space_id
BEGIN
    SELECT RAISE(ABORT, 'a sync run cannot change space');
END;

CREATE TRIGGER card_draft_needs_study
BEFORE INSERT ON card_draft
WHEN (SELECT kind FROM space WHERE id = NEW.space_id) <> 'study'
BEGIN
    SELECT RAISE(ABORT, 'only studies hold drafts');
END;

CREATE TRIGGER card_draft_is_born_proposed
BEFORE INSERT ON card_draft
WHEN NEW.state <> 'proposed' OR EXISTS (SELECT 1 FROM card_draft WHERE id = NEW.id)
BEGIN
    SELECT RAISE(ABORT, 'a new draft is only proposed');
END;

CREATE TRIGGER card_draft_needs_the_running_attempt
BEFORE INSERT ON card_draft
WHEN NEW.item_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM job
    WHERE item_id = NEW.item_id AND kind = 'cards' AND state = 'running' AND attempts = NEW.attempt
)
BEGIN
    SELECT RAISE(ABORT, 'stale draft ticket');
END;

CREATE TRIGGER card_draft_decision_is_final
BEFORE UPDATE ON card_draft
WHEN OLD.state IN ('approved', 'discarded')
BEGIN
    SELECT RAISE(ABORT, 'a decided draft cannot change');
END;

CREATE TRIGGER card_draft_origin_is_fixed
BEFORE UPDATE OF
    id, space_id, proposed_kind, proposed_front, proposed_back, source, content_sha256, run_id, item_id, attempt,
    created_at
ON card_draft
BEGIN
    SELECT RAISE(ABORT, 'the origin of a draft cannot change');
END;
