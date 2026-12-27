CREATE TABLE card (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    space_id TEXT NOT NULL REFERENCES space (id),
    kind TEXT NOT NULL CHECK (kind IN ('basic', 'reversible', 'cloze')),
    front TEXT NOT NULL CHECK (length(front) > 0),
    back TEXT,
    source TEXT,
    suspended INTEGER NOT NULL CHECK (suspended IN (0, 1)),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted_at INTEGER,
    revision INTEGER NOT NULL CHECK (revision >= 1),
    UNIQUE (id, space_id),
    CHECK ((kind = 'cloze') = (back IS NULL))
) STRICT, WITHOUT ROWID;

CREATE INDEX card_by_space ON card (space_id, created_at, id);

CREATE TABLE memory_model (
    id TEXT PRIMARY KEY CHECK (length(id) > 0),
    algorithm TEXT NOT NULL CHECK (length(algorithm) > 0),
    parameters TEXT NOT NULL,
    created_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TABLE study_option (
    space_id TEXT NOT NULL PRIMARY KEY REFERENCES space (id),
    retention REAL NOT NULL CHECK (retention >= 0.7 AND retention < 0.97),
    new_per_day INTEGER NOT NULL CHECK (new_per_day >= 0),
    step_seconds INTEGER NOT NULL CHECK (step_seconds >= 60 AND step_seconds < 86400)
) STRICT, WITHOUT ROWID;

CREATE TABLE card_state (
    card_id TEXT NOT NULL,
    space_id TEXT NOT NULL,
    face TEXT NOT NULL CHECK (face IN ('forward', 'reverse') OR face GLOB 'cloze:[1-9]*'),
    stability REAL NOT NULL,
    difficulty REAL NOT NULL,
    short_stability REAL NOT NULL,
    model_id TEXT NOT NULL REFERENCES memory_model (id),
    last_review_at INTEGER NOT NULL,
    step_seconds INTEGER CHECK (step_seconds >= 0 AND step_seconds < 86400),
    interval_days INTEGER CHECK (interval_days >= 1),
    due_at INTEGER,
    due_day INTEGER,
    PRIMARY KEY (card_id, face),
    FOREIGN KEY (card_id, space_id) REFERENCES card (id, space_id),
    CHECK ((step_seconds IS NULL) <> (interval_days IS NULL)),
    CHECK ((due_at IS NULL) = (step_seconds IS NULL)),
    CHECK ((due_day IS NULL) = (interval_days IS NULL))
) STRICT, WITHOUT ROWID;

CREATE INDEX card_state_by_space ON card_state (space_id);

CREATE TABLE review_log (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    position INTEGER NOT NULL UNIQUE,
    card_id TEXT NOT NULL,
    space_id TEXT NOT NULL,
    face TEXT NOT NULL CHECK (face IN ('forward', 'reverse') OR face GLOB 'cloze:[1-9]*'),
    seq INTEGER NOT NULL CHECK (seq >= 1),
    kind TEXT NOT NULL CHECK (kind IN ('answer', 'undo')),
    at INTEGER NOT NULL,
    study_day INTEGER NOT NULL,
    rating TEXT CHECK (rating IN ('again', 'hard', 'good', 'easy')),
    response_ms INTEGER CHECK (response_ms >= 0),
    previous_step_seconds INTEGER,
    previous_days INTEGER,
    step_seconds INTEGER CHECK (step_seconds >= 0 AND step_seconds < 86400),
    interval_days INTEGER CHECK (interval_days >= 1),
    recall REAL CHECK (recall >= 0 AND recall <= 1),
    model_id TEXT REFERENCES memory_model (id),
    undoes TEXT UNIQUE,
    UNIQUE (card_id, face, seq),
    UNIQUE (id, card_id, face),
    FOREIGN KEY (card_id, space_id) REFERENCES card (id, space_id),
    FOREIGN KEY (undoes, card_id, face) REFERENCES review_log (id, card_id, face),
    CHECK ((kind = 'undo') = (undoes IS NOT NULL)),
    CHECK ((kind = 'answer') = (rating IS NOT NULL)),
    CHECK ((kind = 'answer') = (response_ms IS NOT NULL)),
    CHECK ((kind = 'answer') = (model_id IS NOT NULL)),
    CHECK ((kind = 'answer') = ((step_seconds IS NULL) <> (interval_days IS NULL))),
    CHECK (kind = 'answer' OR (step_seconds IS NULL AND interval_days IS NULL)),
    CHECK (kind = 'answer' OR (previous_step_seconds IS NULL AND previous_days IS NULL AND recall IS NULL)),
    CHECK (previous_step_seconds IS NULL OR previous_days IS NULL)
) STRICT, WITHOUT ROWID;

CREATE INDEX review_log_by_space ON review_log (space_id, position);
CREATE INDEX review_log_by_day ON review_log (space_id, study_day);

CREATE TRIGGER card_needs_study
BEFORE INSERT ON card
WHEN (SELECT kind FROM space WHERE id = NEW.space_id) <> 'study'
BEGIN
    SELECT RAISE(ABORT, 'only studies hold cards');
END;

CREATE TRIGGER card_is_not_replaced_into_another_space
BEFORE INSERT ON card
WHEN EXISTS (SELECT 1 FROM card WHERE id = NEW.id AND space_id <> NEW.space_id)
BEGIN
    SELECT RAISE(ABORT, 'a card cannot change space');
END;

CREATE TRIGGER card_space_is_fixed
BEFORE UPDATE OF space_id ON card
WHEN NEW.space_id <> OLD.space_id
BEGIN
    SELECT RAISE(ABORT, 'a card cannot change space');
END;

CREATE TRIGGER study_option_needs_study
BEFORE INSERT ON study_option
WHEN (SELECT kind FROM space WHERE id = NEW.space_id) <> 'study'
BEGIN
    SELECT RAISE(ABORT, 'only studies have review options');
END;

CREATE TRIGGER study_option_space_is_fixed
BEFORE UPDATE OF space_id ON study_option
WHEN NEW.space_id <> OLD.space_id
BEGIN
    SELECT RAISE(ABORT, 'review options cannot change space');
END;

-- REPLACE deletes without firing delete triggers, so clashes are refused before the insert.
CREATE TRIGGER review_log_is_append_only
BEFORE INSERT ON review_log
WHEN EXISTS (
    SELECT 1 FROM review_log
    WHERE id = NEW.id
        OR position = NEW.position
        OR (card_id = NEW.card_id AND face = NEW.face AND seq = NEW.seq)
        OR undoes = NEW.undoes
)
BEGIN
    SELECT RAISE(ABORT, 'review_log is immutable');
END;

CREATE TRIGGER review_log_undoes_an_answer
BEFORE INSERT ON review_log
WHEN NEW.undoes IS NOT NULL AND (SELECT kind FROM review_log WHERE id = NEW.undoes) <> 'answer'
BEGIN
    SELECT RAISE(ABORT, 'only answers can be undone');
END;

CREATE TRIGGER review_log_refuses_update
BEFORE UPDATE ON review_log
BEGIN
    SELECT RAISE(ABORT, 'review_log is immutable');
END;

CREATE TRIGGER review_log_refuses_delete
BEFORE DELETE ON review_log
BEGIN
    SELECT RAISE(ABORT, 'review_log is immutable');
END;

CREATE TRIGGER memory_model_is_append_only
BEFORE INSERT ON memory_model
WHEN EXISTS (SELECT 1 FROM memory_model WHERE id = NEW.id)
BEGIN
    SELECT RAISE(ABORT, 'a memory model version is immutable');
END;

CREATE TRIGGER memory_model_refuses_update
BEFORE UPDATE ON memory_model
BEGIN
    SELECT RAISE(ABORT, 'a memory model version is immutable');
END;

CREATE TRIGGER memory_model_refuses_delete
BEFORE DELETE ON memory_model
BEGIN
    SELECT RAISE(ABORT, 'a memory model version is immutable');
END;
