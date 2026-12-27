CREATE TABLE backup_run (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    destination TEXT NOT NULL CHECK (destination IN ('folder', 'drive')),
    state TEXT NOT NULL CHECK (state IN ('running', 'completed', 'failed')),
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    failure TEXT CHECK (
        failure IN ('interrupted', 'cancelled', 'snapshot', 'blobs', 'destination', 'full', 'verification')
    ),
    CHECK ((state = 'running') = (finished_at IS NULL)),
    CHECK ((state = 'failed') = (failure IS NOT NULL))
) STRICT, WITHOUT ROWID;

CREATE INDEX backup_run_by_end ON backup_run (destination, state, finished_at);
