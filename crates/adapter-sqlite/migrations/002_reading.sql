CREATE TABLE book (
    sha256 TEXT PRIMARY KEY CHECK (length(sha256) = 64),
    size INTEGER NOT NULL CHECK (size > 0),
    title TEXT CHECK (length(title) > 0),
    authors TEXT NOT NULL,
    language TEXT,
    cover_sha256 TEXT CHECK (length(cover_sha256) = 64),
    cover_type TEXT,
    CHECK ((cover_sha256 IS NULL) = (cover_type IS NULL))
) STRICT, WITHOUT ROWID;

CREATE TABLE study_book (
    space_id TEXT NOT NULL REFERENCES space (id),
    book_sha256 TEXT NOT NULL REFERENCES book (sha256),
    fallback_title TEXT NOT NULL CHECK (length(fallback_title) > 0),
    position TEXT,
    added_at INTEGER NOT NULL,
    PRIMARY KEY (space_id, book_sha256)
) STRICT, WITHOUT ROWID;

CREATE TABLE annotation (
    id TEXT PRIMARY KEY CHECK (length(id) = 36),
    space_id TEXT NOT NULL,
    book_sha256 TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('highlight', 'underline', 'bookmark')),
    color TEXT CHECK (color IN ('yellow', 'green', 'blue', 'pink')),
    cfi TEXT NOT NULL,
    quote TEXT NOT NULL,
    quote_before TEXT NOT NULL,
    quote_after TEXT NOT NULL,
    chapter TEXT NOT NULL,
    note TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    revision INTEGER NOT NULL CHECK (revision >= 1),
    UNIQUE (id, space_id),
    FOREIGN KEY (space_id, book_sha256) REFERENCES study_book (space_id, book_sha256),
    CHECK ((kind = 'highlight') = (color IS NOT NULL))
) STRICT, WITHOUT ROWID;

CREATE INDEX annotation_by_book ON annotation (space_id, book_sha256, created_at);

CREATE TRIGGER study_book_needs_study
BEFORE INSERT ON study_book
WHEN (SELECT kind FROM space WHERE id = NEW.space_id) <> 'study'
BEGIN
    SELECT RAISE(ABORT, 'only studies hold books');
END;

CREATE TRIGGER study_book_space_is_fixed
BEFORE UPDATE OF space_id ON study_book
WHEN NEW.space_id <> OLD.space_id
BEGIN
    SELECT RAISE(ABORT, 'a study book cannot change space');
END;

CREATE TRIGGER annotation_space_is_fixed
BEFORE UPDATE OF space_id ON annotation
WHEN NEW.space_id <> OLD.space_id
BEGIN
    SELECT RAISE(ABORT, 'an annotation cannot change space');
END;
