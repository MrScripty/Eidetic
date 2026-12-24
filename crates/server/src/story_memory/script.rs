//! Reading and searching the saved script.
use std::collections::HashMap;

use rusqlite::named_params;

use super::names::plain;
use super::read::{Answer, Memory, ReadError, wrong};
use super::render::clip;

const FOUND_PASSAGES: usize = 5;
const PASSAGE_CHARS: usize = 240;
/// Most scene text one read_scene returns, about 2,000 tokens.
const SCENE_CHARS: usize = 8_000;

pub(crate) struct ScriptLine {
    pub block_id: String,
    pub number: usize,
    pub kind: String,
    pub text: String,
    pub by_writer: bool,
    /// Who speaks, on dialogue.
    pub speaker: Option<String>,
}

impl ScriptLine {
    pub fn display(&self) -> String {
        let text = self.text.trim();
        match (&self.speaker, self.kind.as_str()) {
            (Some(speaker), "dialogue") => format!("{speaker}: {text}"),
            (_, "note") => format!("[note] {text}"),
            _ => text.to_owned(),
        }
    }
}

struct Hit {
    scene: u32,
    block_id: String,
    total: usize,
}

impl Memory<'_> {
    /// The saved lines of some scenes, their beats included, in script order.
    pub fn lines(&self, scenes: &[u32]) -> Result<HashMap<u32, Vec<ScriptLine>>, ReadError> {
        let mut statement = self.conn.prepare_cached(
            "WITH source AS MATERIALIZED (
                SELECT s.number, n.id FROM story_scenes s JOIN nodes n ON n.id = s.node_id
                WHERE s.number IN (SELECT value FROM json_each(:scenes))
                UNION ALL
                SELECT s.number, beat.id FROM story_scenes s
                JOIN nodes beat ON beat.parent_id = s.node_id AND beat.level = 'Beat'
                WHERE s.number IN (SELECT value FROM json_each(:scenes))
             )
             SELECT source.number, b.id, b.block_kind, b.text, EXISTS (
                SELECT 1 FROM script_spans sp WHERE sp.block_id = b.id
                  AND sp.deleted_event_id IS NULL AND sp.provenance = 'user_edited')
             FROM source
             JOIN script_segments g ON g.source_node_id = source.id
                AND g.document_id = 'script.document.main' AND g.deleted_event_id IS NULL
             JOIN script_blocks b ON b.segment_id = g.id AND b.deleted_event_id IS NULL
             ORDER BY source.number, g.start_ms, g.sort_order, g.id, b.sort_order, b.id",
        )?;
        let mut rows =
            statement.query(named_params! { ":scenes": serde_json::to_string(scenes)? })?;
        let mut lines: HashMap<u32, Vec<ScriptLine>> = HashMap::new();
        while let Some(row) = rows.next()? {
            let scene = lines.entry(row.get(0)?).or_default();
            let kind: String = row.get(2)?;
            let speaker = match kind.as_str() {
                "dialogue" | "parenthetical" => scene.last().and_then(|last| {
                    if last.kind == "character" {
                        Some(last.text.trim().to_owned())
                    } else {
                        last.speaker.clone()
                    }
                }),
                _ => None,
            };
            scene.push(ScriptLine {
                block_id: row.get(1)?,
                number: scene.len() + 1,
                kind,
                text: row.get(3)?,
                by_writer: row.get(4)?,
                speaker,
            });
        }
        Ok(lines)
    }

    pub fn read_scene(&self, scene: &str, from_line: usize) -> Result<Answer, ReadError> {
        let scene = self.scene(scene)?;
        let lines = self.lines(&[scene.number])?.remove(&scene.number);
        let place = self.rank(scene) + 1;
        let mut text = format!(
            "{}, {place} of {} in story order.\n",
            scene.label(),
            self.order.scenes.len()
        );
        let Some(lines) = lines else {
            text.push_str("Nothing is written in this scene yet.");
            return Ok(Answer {
                text,
                ..Answer::default()
            });
        };
        if from_line > lines.len() {
            return wrong(format!(
                "{} has {} lines. Send from_line between 1 and {}, or leave it out.",
                scene.handle(),
                lines.len(),
                lines.len()
            ));
        }
        let start = text.chars().count();
        for line in &lines[from_line.max(1) - 1..] {
            let shown = format!(
                "{} {}{}\n",
                line.number,
                if line.by_writer { "[writer] " } else { "" },
                line.display()
            );
            let used = text.chars().count() - start;
            if used > 0 && used + shown.chars().count() > SCENE_CHARS {
                text.push_str(&format!(
                    "and {} more lines. Send from_line {} to continue.\n",
                    lines.len() + 1 - line.number,
                    line.number
                ));
                break;
            }
            text.push_str(&shown);
        }
        Ok(Answer {
            text: text.trim_end().to_owned(),
            ..Answer::default()
        })
    }

    pub fn find_in_script(
        &self,
        words: &str,
        scene: &str,
        include_later: bool,
    ) -> Result<Answer, ReadError> {
        let scene = self.scene(scene)?;
        let at = self.rank(scene);
        let terms: Vec<String> = plain(words)
            .split(' ')
            .filter(|word| !word.is_empty())
            .take(12)
            .map(|word| format!("\"{word}\""))
            .collect();
        if terms.is_empty() {
            return wrong("Send words as one or more words that appear in the script.");
        }
        let until = if include_later {
            self.order.scenes.len()
        } else {
            at + 1
        };
        // All the words in one line first; any of them when none has them all.
        let mut found = self.search(&terms.join(" "), until)?;
        let mut loose = false;
        if found.is_empty() && terms.len() > 1 {
            found = self.search(&terms.join(" OR "), until)?;
            loose = true;
        }
        let shown = clip(words, 60);
        let Some(total) = found.first().map(|found| found.total) else {
            let hint = if include_later {
                "Try fewer or different words."
            } else {
                "Only scenes up to this one were searched. Try other words, or include_later true."
            };
            return Ok(Answer {
                text: format!("No line has \"{shown}\". {hint}"),
                ..Answer::default()
            });
        };
        let scenes: Vec<u32> = found.iter().map(|found| found.scene).collect();
        let lines = self.lines(&scenes)?;
        let mut text = if loose {
            format!("No line has all of \"{shown}\". Closest:\n")
        } else {
            String::new()
        };
        for hit in &found {
            let line = lines
                .get(&hit.scene)
                .and_then(|lines| lines.iter().find(|line| line.block_id == hit.block_id));
            let (Some(line), Some(place)) = (line, self.order.get(hit.scene)) else {
                continue;
            };
            let later = if self.rank(place) > at {
                format!(" (later than S{}, not known yet)", scene.number)
            } else {
                String::new()
            };
            text.push_str(&format!(
                "{} line {}{later}: {}\n",
                place.label(),
                line.number,
                clip(&line.display(), PASSAGE_CHARS)
            ));
        }
        if total > found.len() {
            text.push_str(&format!(
                "and {} more lines. Add words to narrow this.\n",
                total - found.len()
            ));
        }
        Ok(Answer {
            text: text.trim_end().to_owned(),
            ..Answer::default()
        })
    }

    fn search(&self, query: &str, until: usize) -> Result<Vec<Hit>, ReadError> {
        let mut statement = self.conn.prepare_cached(
            "WITH hit AS MATERIALIZED (
                SELECT rowid AS row, bm25(story_script_fts) AS score
                FROM story_script_fts WHERE story_script_fts MATCH :query
             )
             SELECT s.number, b.id, count(*) OVER ()
             FROM hit JOIN story_script_rows r ON r.row = hit.row
             JOIN script_blocks b ON b.id = r.block_id AND b.deleted_event_id IS NULL
             JOIN script_segments g ON g.id = b.segment_id AND g.deleted_event_id IS NULL
                AND g.document_id = 'script.document.main'
             JOIN nodes n ON n.id = g.source_node_id
             JOIN story_scenes s
                ON s.node_id = CASE n.level WHEN 'Beat' THEN n.parent_id ELSE n.id END
             WHERE :ranks ->> s.number < :until
             ORDER BY hit.score, :ranks ->> s.number DESC, b.sort_order
             LIMIT :limit",
        )?;
        Ok(statement
            .query_map(
                named_params! {
                    ":ranks": self.order.ranks_json(), ":query": query,
                    ":until": until as i64, ":limit": FOUND_PASSAGES as i64
                },
                |row| {
                    Ok(Hit {
                        scene: row.get(0)?,
                        block_id: row.get(1)?,
                        total: row.get::<_, i64>(2)? as usize,
                    })
                },
            )?
            .collect::<Result<Vec<_>, _>>()?)
    }
}
