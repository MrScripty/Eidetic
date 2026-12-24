//! Tables for story facts, story order, receipts and script search.
use rusqlite::Connection;

use crate::history_store::HistoryStoreError;

// `story_scenes.number` is the lasting handle a model sees as `S12`. It comes
// from a trigger because scenes are created by several writers, and because the
// broad project save deletes and re-inserts every node.
const TABLES_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS story_scenes (
    number          INTEGER PRIMARY KEY AUTOINCREMENT,
    node_id         TEXT NOT NULL UNIQUE,
    placement       TEXT CHECK (placement IN ('before', 'after', 'before_story')),
    anchor          INTEGER REFERENCES story_scenes(number),
    placed_event_id TEXT REFERENCES change_events(id),
    CHECK (COALESCE(placement IN ('before', 'after'), 0) = (anchor IS NOT NULL))
);
CREATE TRIGGER IF NOT EXISTS story_scene_number_on_insert
AFTER INSERT ON nodes
WHEN NEW.level = 'Scene' AND NOT EXISTS (SELECT 1 FROM story_scenes WHERE node_id = NEW.id)
BEGIN
    INSERT INTO story_scenes (node_id) VALUES (NEW.id);
END;
CREATE TRIGGER IF NOT EXISTS story_scene_number_on_level
AFTER UPDATE OF level ON nodes
WHEN NEW.level = 'Scene' AND NOT EXISTS (SELECT 1 FROM story_scenes WHERE node_id = NEW.id)
BEGIN
    INSERT INTO story_scenes (node_id) VALUES (NEW.id);
END;

CREATE TABLE IF NOT EXISTS story_facts (
    number           INTEGER PRIMARY KEY AUTOINCREMENT,
    id               TEXT NOT NULL UNIQUE,
    address          TEXT NOT NULL CHECK (address <> ''),
    subject_node_id  TEXT NOT NULL REFERENCES bible_graph_nodes(id),
    kind             TEXT NOT NULL CHECK (kind <> ''),
    object_node_id   TEXT REFERENCES bible_graph_nodes(id),
    value_text       TEXT,
    negated          INTEGER NOT NULL CHECK (negated IN (0, 1)),
    holder_node_id   TEXT REFERENCES bible_graph_nodes(id),
    stance           TEXT,
    from_scene       INTEGER REFERENCES story_scenes(number),
    from_order       INTEGER NOT NULL,
    until_scene      INTEGER REFERENCES story_scenes(number),
    stated_scene     INTEGER REFERENCES story_scenes(number),
    source           TEXT NOT NULL CHECK (source IN ('writer', 'ai', 'imported')),
    status           TEXT NOT NULL CHECK (status IN ('current', 'question', 'retired')),
    disputes         INTEGER REFERENCES story_facts(number),
    replaces         INTEGER REFERENCES story_facts(number),
    evidence_json    TEXT,
    run_id           TEXT,
    created_event_id TEXT NOT NULL REFERENCES change_events(id),
    updated_event_id TEXT NOT NULL REFERENCES change_events(id),
    CHECK (object_node_id IS NOT NULL OR value_text IS NOT NULL),
    CHECK ((holder_node_id IS NULL) = (stance IS NULL))
);
CREATE INDEX IF NOT EXISTS idx_story_facts_address ON story_facts(address, status);
CREATE INDEX IF NOT EXISTS idx_story_facts_subject ON story_facts(subject_node_id, status, address);
CREATE INDEX IF NOT EXISTS idx_story_facts_object
    ON story_facts(object_node_id, status, address) WHERE object_node_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_story_facts_holder
    ON story_facts(holder_node_id, status, address) WHERE holder_node_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_story_facts_from ON story_facts(from_scene, status);
CREATE INDEX IF NOT EXISTS idx_story_facts_stated ON story_facts(stated_scene, status);
CREATE INDEX IF NOT EXISTS idx_story_facts_question
    ON story_facts(number) WHERE status = 'question';
CREATE INDEX IF NOT EXISTS idx_story_facts_replaces
    ON story_facts(replaces) WHERE replaces IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_script_segments_source ON script_segments(source_node_id);
CREATE TABLE IF NOT EXISTS story_script_rows (
    row      INTEGER PRIMARY KEY,
    block_id TEXT NOT NULL UNIQUE
);
CREATE VIRTUAL TABLE IF NOT EXISTS story_script_fts USING fts5(
    text, content='', contentless_delete=1, tokenize='porter unicode61 remove_diacritics 2'
);
CREATE TRIGGER IF NOT EXISTS story_script_on_insert AFTER INSERT ON script_blocks
BEGIN
    INSERT INTO story_script_rows (block_id) VALUES (NEW.id);
    INSERT INTO story_script_fts (rowid, text)
        SELECT row, NEW.text FROM story_script_rows WHERE block_id = NEW.id;
END;
CREATE TRIGGER IF NOT EXISTS story_script_on_text AFTER UPDATE OF text ON script_blocks
WHEN NEW.text IS NOT OLD.text
BEGIN
    UPDATE story_script_fts SET text = NEW.text
        WHERE rowid = (SELECT row FROM story_script_rows WHERE block_id = NEW.id);
END;
CREATE TRIGGER IF NOT EXISTS story_script_on_delete AFTER DELETE ON script_blocks
BEGIN
    DELETE FROM story_script_fts
        WHERE rowid = (SELECT row FROM story_script_rows WHERE block_id = OLD.id);
    DELETE FROM story_script_rows WHERE block_id = OLD.id;
END;

CREATE TABLE IF NOT EXISTS story_scene_receipts (
    scene    INTEGER NOT NULL REFERENCES story_scenes(number),
    fact     INTEGER NOT NULL REFERENCES story_facts(number),
    event_id TEXT NOT NULL REFERENCES change_events(id),
    PRIMARY KEY (scene, fact)
);
CREATE INDEX IF NOT EXISTS idx_story_scene_receipts_fact ON story_scene_receipts(fact, scene);
"#;

/// Added after the tables above, so projects that have those still need it.
/// A fact's `stated_scene` names one scene; this lists every generated scene or
/// beat whose saved text states it, so writing one again can tell what it alone
/// was responsible for.
const STATEMENTS_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS story_fact_statements (
    node_id  TEXT NOT NULL,
    fact     INTEGER NOT NULL REFERENCES story_facts(number),
    event_id TEXT NOT NULL REFERENCES change_events(id),
    PRIMARY KEY (node_id, fact)
);
CREATE INDEX IF NOT EXISTS idx_story_fact_statements_fact ON story_fact_statements(fact, node_id);
"#;

// Existing scenes are numbered in screen order, once, when the tables are made.
const BACKFILL_SQL: &str = r#"
INSERT INTO story_scenes (node_id)
    SELECT id FROM nodes
    WHERE level = 'Scene'
    ORDER BY start_ms, sort_order, id;
INSERT INTO story_script_rows (block_id)
    SELECT id FROM script_blocks;
INSERT INTO story_script_fts (rowid, text)
    SELECT r.row, b.text FROM story_script_rows r JOIN script_blocks b ON b.id = r.block_id;
"#;

/// Whether this project already has story memory. A read-only caller checks
/// this instead of creating anything.
pub(crate) fn exists(conn: &Connection) -> Result<bool, HistoryStoreError> {
    has_table(conn, "story_scene_receipts")
}

fn has_table(conn: &Connection, name: &str) -> Result<bool, HistoryStoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [name],
        |row| row.get(0),
    )?)
}

/// Create the tables and number existing scenes, all or nothing. Projects from
/// before story memory get it the first time they are saved or written to.
pub(crate) fn create_schema(conn: &Connection) -> Result<(), HistoryStoreError> {
    if exists(conn)? {
        if !has_table(conn, "story_fact_statements")? {
            conn.execute_batch(STATEMENTS_SQL)?;
        }
        return Ok(());
    }
    crate::bible_graph_store::create_schema(conn)?;
    crate::timeline_node_store::create_schema(conn)?;
    crate::script_store::create_schema(conn)?;
    crate::context_influence_store::create_schema(conn)?;
    let statements = format!("{TABLES_SQL}{STATEMENTS_SQL}{BACKFILL_SQL}");
    if conn.is_autocommit() {
        let tx =
            rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch(&statements)?;
        tx.commit()?;
    } else {
        conn.execute_batch(&statements)?;
    }
    Ok(())
}
