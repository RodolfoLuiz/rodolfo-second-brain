CREATE TABLE annotation_class (
    annotation_id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL,
    class_id TEXT NOT NULL REFERENCES class_event (id),
    FOREIGN KEY (annotation_id, space_id) REFERENCES annotation (id, space_id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;

CREATE INDEX annotation_class_by_class ON annotation_class (class_id, space_id);

CREATE TABLE class_book (
    class_id TEXT PRIMARY KEY REFERENCES class_event (id) ON DELETE CASCADE,
    space_id TEXT NOT NULL,
    book_sha256 TEXT NOT NULL,
    FOREIGN KEY (space_id, book_sha256) REFERENCES study_book (space_id, book_sha256) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;

CREATE INDEX class_book_by_book ON class_book (space_id, book_sha256);

CREATE TRIGGER annotation_class_insert_keeps_study
BEFORE INSERT ON annotation_class
WHEN EXISTS (
    SELECT 1 FROM class_event
    WHERE id = NEW.class_id AND (note_space_id <> NEW.space_id OR reserved_space_id <> NEW.space_id)
) OR EXISTS (
    SELECT 1 FROM annotation_class WHERE class_id = NEW.class_id AND space_id <> NEW.space_id
)
BEGIN
    SELECT RAISE(ABORT, 'the class belongs to another study');
END;

CREATE TRIGGER annotation_class_update_keeps_study
BEFORE UPDATE ON annotation_class
WHEN EXISTS (
    SELECT 1 FROM class_event
    WHERE id = NEW.class_id AND (note_space_id <> NEW.space_id OR reserved_space_id <> NEW.space_id)
) OR EXISTS (
    SELECT 1 FROM annotation_class WHERE class_id = NEW.class_id AND space_id <> NEW.space_id
)
BEGIN
    SELECT RAISE(ABORT, 'the class belongs to another study');
END;
