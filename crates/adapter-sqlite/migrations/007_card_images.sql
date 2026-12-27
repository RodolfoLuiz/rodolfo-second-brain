CREATE TABLE card_image (
    card_id TEXT NOT NULL,
    space_id TEXT NOT NULL,
    sha256 TEXT NOT NULL CHECK (length(sha256) = 64),
    PRIMARY KEY (card_id, sha256),
    FOREIGN KEY (card_id, space_id) REFERENCES card (id, space_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX card_image_by_hash ON card_image (space_id, sha256);

-- Lets the reference below carry the space, so a draft never holds an image for another one.
CREATE UNIQUE INDEX card_draft_in_space ON card_draft (id, space_id);

CREATE TABLE draft_image (
    draft_id TEXT NOT NULL,
    space_id TEXT NOT NULL,
    sha256 TEXT NOT NULL CHECK (length(sha256) = 64),
    PRIMARY KEY (draft_id, sha256),
    FOREIGN KEY (draft_id, space_id) REFERENCES card_draft (id, space_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX draft_image_by_hash ON draft_image (space_id, sha256);

CREATE VIEW space_image (space_id, sha256) AS
SELECT space_id, sha256 FROM attachment
UNION ALL
SELECT space_id, sha256 FROM card_image
UNION ALL
SELECT space_id, sha256 FROM draft_image;

INSERT OR IGNORE INTO card_image (card_id, space_id, sha256)
SELECT card.id, card.space_id, attachment.sha256
FROM card
JOIN attachment ON attachment.space_id = card.space_id
WHERE card.deleted_at IS NULL
    AND instr(lower(card.front || char(10) || ifnull(card.back, '')), 'attachment:' || attachment.sha256) > 0;

INSERT OR IGNORE INTO draft_image (draft_id, space_id, sha256)
SELECT card_draft.id, card_draft.space_id, attachment.sha256
FROM card_draft
JOIN attachment ON attachment.space_id = card_draft.space_id
WHERE card_draft.state IN ('proposed', 'edited')
    AND instr(lower(card_draft.front || char(10) || ifnull(card_draft.back, '')), 'attachment:' || attachment.sha256) > 0;

-- A card or a pending draft only takes images its own space already holds.
CREATE TRIGGER card_image_on_insert
AFTER INSERT ON card
WHEN NEW.deleted_at IS NULL
    AND instr(lower(NEW.front || char(10) || ifnull(NEW.back, '')), 'attachment:') > 0
BEGIN
    INSERT OR IGNORE INTO card_image (card_id, space_id, sha256)
    SELECT NEW.id, NEW.space_id, owned.sha256
    FROM space_image AS owned
    WHERE owned.space_id = NEW.space_id
        AND instr(lower(NEW.front || char(10) || ifnull(NEW.back, '')), 'attachment:' || owned.sha256) > 0;
END;

-- Insert before delete: the card being edited may be the last holder of an image it keeps.
CREATE TRIGGER card_image_on_update
AFTER UPDATE OF front, back, deleted_at ON card
BEGIN
    INSERT OR IGNORE INTO card_image (card_id, space_id, sha256)
    SELECT NEW.id, NEW.space_id, owned.sha256
    FROM space_image AS owned
    WHERE owned.space_id = NEW.space_id AND NEW.deleted_at IS NULL
        AND instr(lower(NEW.front || char(10) || ifnull(NEW.back, '')), 'attachment:' || owned.sha256) > 0;

    DELETE FROM card_image
    WHERE card_id = NEW.id
        AND (NEW.deleted_at IS NOT NULL
            OR instr(lower(NEW.front || char(10) || ifnull(NEW.back, '')), 'attachment:' || sha256) = 0);
END;

CREATE TRIGGER draft_image_on_insert
AFTER INSERT ON card_draft
WHEN NEW.state IN ('proposed', 'edited')
    AND instr(lower(NEW.front || char(10) || ifnull(NEW.back, '')), 'attachment:') > 0
BEGIN
    INSERT OR IGNORE INTO draft_image (draft_id, space_id, sha256)
    SELECT NEW.id, NEW.space_id, owned.sha256
    FROM space_image AS owned
    WHERE owned.space_id = NEW.space_id
        AND instr(lower(NEW.front || char(10) || ifnull(NEW.back, '')), 'attachment:' || owned.sha256) > 0;
END;

-- Approval writes the card first, so the card takes the image while the draft still holds it.
CREATE TRIGGER draft_image_on_update
AFTER UPDATE OF front, back, state ON card_draft
BEGIN
    INSERT OR IGNORE INTO draft_image (draft_id, space_id, sha256)
    SELECT NEW.id, NEW.space_id, owned.sha256
    FROM space_image AS owned
    WHERE owned.space_id = NEW.space_id AND NEW.state IN ('proposed', 'edited')
        AND instr(lower(NEW.front || char(10) || ifnull(NEW.back, '')), 'attachment:' || owned.sha256) > 0;

    DELETE FROM draft_image
    WHERE draft_id = NEW.id
        AND (NEW.state NOT IN ('proposed', 'edited')
            OR instr(lower(NEW.front || char(10) || ifnull(NEW.back, '')), 'attachment:' || sha256) = 0);
END;

CREATE TRIGGER draft_image_on_delete
BEFORE DELETE ON card_draft
BEGIN
    DELETE FROM draft_image WHERE draft_id = OLD.id;
END;
