CREATE TABLE model_option (
    space_id TEXT NOT NULL PRIMARY KEY REFERENCES space (id),
    automatic INTEGER NOT NULL CHECK (automatic IN (0, 1)),
    last_attempt_at INTEGER
) STRICT, WITHOUT ROWID;

CREATE TABLE model_evaluation (
    position INTEGER PRIMARY KEY,
    space_id TEXT NOT NULL REFERENCES space (id),
    at INTEGER NOT NULL,
    cut_at INTEGER NOT NULL,
    training INTEGER NOT NULL CHECK (training >= 0),
    general_training INTEGER NOT NULL CHECK (general_training >= 0),
    validation INTEGER NOT NULL CHECK (validation >= 0),
    active_model_id TEXT NOT NULL REFERENCES memory_model (id),
    active_log_loss REAL NOT NULL,
    general_log_loss REAL NOT NULL,
    general_mean REAL NOT NULL,
    general_low REAL NOT NULL,
    general_high REAL NOT NULL,
    study_log_loss REAL NOT NULL,
    study_mean REAL NOT NULL,
    study_low REAL NOT NULL,
    study_high REAL NOT NULL,
    activated_model_id TEXT REFERENCES memory_model (id)
) STRICT;

CREATE TABLE model_activation (
    position INTEGER PRIMARY KEY,
    space_id TEXT NOT NULL REFERENCES space (id),
    at INTEGER NOT NULL,
    cause TEXT NOT NULL CHECK (cause IN ('evaluation', 'restored', 'pinned')),
    model_id TEXT NOT NULL REFERENCES memory_model (id),
    level TEXT NOT NULL CHECK (level IN ('default', 'general', 'study')),
    previous_model_id TEXT NOT NULL REFERENCES memory_model (id),
    previous_level TEXT NOT NULL CHECK (previous_level IN ('default', 'general', 'study'))
) STRICT;

CREATE INDEX model_evaluation_by_space ON model_evaluation (space_id, position);
CREATE INDEX model_activation_by_space ON model_activation (space_id, position);

-- REPLACE deletes without firing delete triggers, so clashes are refused before the insert.
CREATE TRIGGER model_evaluation_is_append_only
BEFORE INSERT ON model_evaluation
WHEN EXISTS (SELECT 1 FROM model_evaluation WHERE position = NEW.position)
BEGIN
    SELECT RAISE(ABORT, 'a model evaluation is immutable');
END;

CREATE TRIGGER model_evaluation_refuses_update
BEFORE UPDATE ON model_evaluation
BEGIN
    SELECT RAISE(ABORT, 'a model evaluation is immutable');
END;

CREATE TRIGGER model_evaluation_refuses_delete
BEFORE DELETE ON model_evaluation
BEGIN
    SELECT RAISE(ABORT, 'a model evaluation is immutable');
END;

CREATE TRIGGER model_activation_is_append_only
BEFORE INSERT ON model_activation
WHEN EXISTS (SELECT 1 FROM model_activation WHERE position = NEW.position)
BEGIN
    SELECT RAISE(ABORT, 'a model activation is immutable');
END;

CREATE TRIGGER model_activation_refuses_update
BEFORE UPDATE ON model_activation
BEGIN
    SELECT RAISE(ABORT, 'a model activation is immutable');
END;

CREATE TRIGGER model_activation_refuses_delete
BEFORE DELETE ON model_activation
BEGIN
    SELECT RAISE(ABORT, 'a model activation is immutable');
END;
