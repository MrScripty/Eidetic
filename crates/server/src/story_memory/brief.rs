//! Everything a writer needs before a scene is written, within a fixed size.
use std::collections::HashMap;

use eidetic_core::contracts::{StoryFactKind, StoryFactSource};
use eidetic_core::timeline::node::NodeContent;
use rusqlite::{OptionalExtension, named_params};

use super::facts::{self, Fact, Select};
use super::names::Entry;
use super::order::Scene;
use super::read::{Answer, Memory, ReadError, later_heading, settled_at};
use super::render::{clip, fact_line, statement};

/// Hard limit on a brief, about 1,500 tokens.
pub(crate) const BRIEF_CHARS: usize = 6_000;
const ENTRIES: usize = 12;
const LATER_FACTS: usize = 5;

struct Section {
    heading: String,
    /// Each line with the fact it shows, when it shows one.
    lines: Vec<(String, Option<u32>)>,
    /// Lines already left out, before any trimming for size.
    omitted: usize,
    /// Sections with the lowest number lose lines first.
    keep: u8,
    more: &'static str,
}

impl Section {
    fn new(heading: impl Into<String>, keep: u8, max: usize, more: &'static str) -> Self {
        Self {
            heading: heading.into(),
            lines: Vec::with_capacity(max),
            omitted: 0,
            keep,
            more,
        }
    }

    fn facts(mut self, facts: &[&Fact], max: usize, note: impl Fn(&Fact) -> String) -> Self {
        self.lines = facts
            .iter()
            .take(max)
            .map(|fact| (fact_line(fact) + &note(fact), Some(fact.number)))
            .collect();
        self.omitted = facts.len().saturating_sub(max);
        self
    }

    fn text(mut self, lines: impl IntoIterator<Item = String>) -> Self {
        self.lines
            .extend(lines.into_iter().map(|line| (line, None)));
        self
    }

    fn render(&self) -> String {
        if self.lines.is_empty() && self.omitted == 0 {
            return String::new();
        }
        let mut text = format!("\n{}\n", self.heading);
        for (line, _) in &self.lines {
            text.push_str(line);
            text.push('\n');
        }
        if self.omitted > 0 {
            text.push_str(&format!("and {} more. {}\n", self.omitted, self.more));
        }
        text
    }
}

impl Memory<'_> {
    pub fn scene_brief(&self, given: &str) -> Result<Answer, ReadError> {
        let scene = self.scene(given)?;
        let at = self.rank(scene);
        let around = [at.checked_sub(1), Some(at + 1)]
            .into_iter()
            .flatten()
            .filter_map(|rank| self.order.scenes.get(rank));
        let numbers: Vec<u32> = std::iter::once(scene)
            .chain(around)
            .map(|s| s.number)
            .collect();
        let contents = self.contents(&numbers)?;
        let empty = Vec::new();
        let own = contents.get(&scene.number).unwrap_or(&empty);
        let script = self
            .lines(&[scene.number])?
            .remove(&scene.number)
            .unwrap_or_default();
        let starting = facts::starting_in(self.conn, scene.number)?;

        let entries = self.people_and_things(scene, own, &script, &starting)?;
        let ids: Vec<String> = entries.iter().map(|entry| entry.id.clone()).collect();
        let mut current = facts::current(self.conn, &self.order, at, &Select::About(&ids))?;
        let wrong = self.wrong_beliefs(&current, at)?;
        let settled = settled_at(&current);
        self.sort_for(&mut current, &ids);

        let mut head = format!("{}\n{}\n", scene.label(), self.when(scene, at));
        if entries.is_empty() {
            head.push_str("No bible entry is named in this scene yet, so no facts are listed.\n");
        } else {
            let names = |place: bool| {
                entries
                    .iter()
                    .filter(|entry| (entry.schema == "location") == place)
                    .map(|entry| entry.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            for (label, names) in [("Where", names(true)), ("In this scene", names(false))] {
                if !names.is_empty() {
                    head.push_str(&format!("{label}: {names}\n"));
                }
            }
        }

        let group = |wanted: &dyn Fn(&Fact) -> bool| {
            current
                .iter()
                .filter(|fact| wanted(fact))
                .collect::<Vec<_>>()
        };
        let minds = |fact: &Fact| fact.holder.is_some() || fact.kind == StoryFactKind::Knows;
        let ties = |fact: &Fact| fact.kind == StoryFactKind::Relationship;
        let aims = |fact: &Fact| fact.kind == StoryFactKind::Goal;
        let of_writer: Vec<&Fact> = starting
            .iter()
            .filter(|fact| fact.source == StoryFactSource::Writer)
            .collect();
        let of_ai: Vec<&Fact> = starting
            .iter()
            .filter(|fact| fact.source != StoryFactSource::Writer)
            .collect();
        let later = facts::later(self.conn, &self.order, at, &Select::About(&ids))?;
        let waiting: Vec<Fact> = facts::questions(self.conn)?
            .into_iter()
            .filter(|fact| fact.named().any(|named| ids.contains(&named.node_id)))
            .collect();
        let notes = own
            .iter()
            .filter(|part| !part.notes.trim().is_empty())
            .map(|part| clip(&part.notes, 700))
            .take(6);
        let mut writer_lines = Section::new(
            "The writer's own lines, to keep word for word:",
            9,
            0,
            "Call read_scene to see them.",
        );
        for line in script.iter().filter(|line| line.by_writer) {
            // A clipped line could be copied back wrong, so long ones are left out whole.
            if writer_lines.lines.len() < 12 && line.text.chars().count() <= 600 {
                writer_lines
                    .lines
                    .push((format!("line {} {}", line.number, line.display()), None));
            } else {
                writer_lines.omitted += 1;
            }
        }
        const ASK: &str = "Call look_up with a name to see them.";
        let mut sections = vec![
            Section::new("The writer's notes for this scene:", 8, 0, "").text(notes),
            writer_lines,
            Section::new("This scene must set (writer):", 8, 0, ASK)
                .facts(&of_writer, 10, |_| String::new()),
            Section::new("Already planned for this scene (AI):", 5, 0, ASK).facts(
                &of_ai,
                10,
                |_| String::new(),
            ),
            Section::new("True as this scene begins:", 7, 0, ASK).facts(
                &group(&|fact| !minds(fact) && !ties(fact) && !aims(fact)),
                24,
                |_| String::new(),
            ),
            Section::new("Who knows, believes or claims what:", 6, 0, ASK).facts(
                &group(&minds),
                10,
                |fact| {
                    wrong
                        .get(&fact.number)
                        .map(|truth| format!(" - wrong, see F{truth}"))
                        .unwrap_or_default()
                },
            ),
            Section::new("Relationships:", 5, 0, ASK).facts(
                &group(&|fact| !minds(fact) && ties(fact)),
                8,
                |_| String::new(),
            ),
            Section::new("Goals:", 5, 0, ASK).facts(
                &group(&|fact| !minds(fact) && aims(fact)),
                8,
                |_| String::new(),
            ),
            Section::new("From the bible:", 3, 0, "").text(self.bible_lines(&ids, 3)?),
            Section::new(later_heading(scene), 4, 0, "").text(self.later_lines(
                later,
                &settled,
                scene.number,
                LATER_FACTS,
            )),
            Section::new(
                "Waiting for the writer to decide, so don't rely on either:",
                4,
                0,
                "",
            )
            .text(waiting.iter().take(4).map(|fact| {
                format!(
                    "{}{}",
                    statement(fact),
                    fact.disputes
                        .map(|other| format!(" - disagrees with F{other}"))
                        .unwrap_or_default()
                )
            })),
            Section::new("Scenes either side, in story order:", 4, 0, "")
                .text(self.either_side(at, &contents)),
        ];
        trim(
            &mut sections,
            BRIEF_CHARS.saturating_sub(head.chars().count()),
        );

        // Facts this scene sets, or that come later, are not what it was given.
        let shown = sections
            .iter()
            .flat_map(|section| section.lines.iter().filter_map(|(_, fact)| *fact));
        let given = shown
            .filter(|number| current.iter().any(|fact| fact.number == *number))
            .collect();
        let body: String = sections.iter().map(Section::render).collect();
        Ok(Answer {
            text: (head + &body).trim_end().to_owned(),
            given,
            entries: ids,
        })
    }

    fn when(&self, scene: &Scene, at: usize) -> String {
        let total = self.order.scenes.len();
        let mut text = format!("Happens {} of {total} in story order", at + 1);
        if scene.lost_anchor {
            text.push_str(
                ", assumed from the screen because the scene it was placed against is gone.",
            );
        } else if scene.placed {
            text.push_str(&format!(
                ", placed by the writer. Shown {} of {total} on screen",
                scene.screen + 1
            ));
            if let Some(before) = scene
                .screen
                .checked_sub(1)
                .and_then(|screen| self.order.on_screen(screen))
            {
                text.push_str(&format!(", after {}", before.label()));
                if self.order.rank(before.number) > Some(at) {
                    text.push_str(", which happens later");
                }
            }
            text.push('.');
        } else {
            text.push_str(", assumed from where it is shown.");
        }
        text
    }

    /// Assigned to the scene by hand or by the AI, named in its notes or lines,
    /// or given a fact here. The first of those reasons decides the order.
    fn people_and_things(
        &self,
        scene: &Scene,
        contents: &[NodeContent],
        script: &[super::script::ScriptLine],
        starting: &[Fact],
    ) -> Result<Vec<&Entry>, ReadError> {
        let mut statement = self.conn.prepare_cached(
            "SELECT r.bible_node_id FROM (
                SELECT id FROM nodes WHERE id = :scene
                UNION ALL SELECT id FROM nodes WHERE parent_id = :scene AND level = 'Beat'
             ) target
             JOIN context_influence_records r ON r.evaluation_id = (
                SELECT e.id FROM context_evaluations e
                WHERE e.target_node_id = target.id AND e.deleted_event_id IS NULL
                ORDER BY e.created_at_ms DESC, e.id DESC LIMIT 1)
             WHERE r.deleted_event_id IS NULL AND r.bible_node_id IS NOT NULL
               AND r.influence_kind = 'direct'
               AND r.provenance IN ('user_selected', 'ai_selected')
             ORDER BY r.provenance = 'user_selected' DESC, r.sort_order, r.id",
        )?;
        let assigned = statement
            .query_map(named_params! { ":scene": scene.node_id }, |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut text = scene.title.clone();
        for part in contents {
            text.push_str(&format!("\n{}\n{}", part.notes, part.content));
        }
        for line in script {
            text.push_str(&format!("\n{}", line.text));
        }
        let mut entries: Vec<&Entry> = Vec::new();
        let found = assigned
            .iter()
            .filter_map(|id| self.cast.get(id))
            .chain(
                starting
                    .iter()
                    .flat_map(Fact::named)
                    .filter_map(|named| self.cast.get(&named.node_id)),
            )
            .chain(self.cast.mentioned(&text));
        for entry in found {
            if entries.len() < ENTRIES && !entries.contains(&entry) {
                entries.push(entry);
            }
        }
        Ok(entries)
    }

    /// Notes and text of the scenes, each scene's own first and then its beats'.
    fn contents(&self, scenes: &[u32]) -> Result<HashMap<u32, Vec<NodeContent>>, ReadError> {
        let mut statement = self.conn.prepare_cached(
            "SELECT s.number, n.content_json, 0 AS place, n.start_ms, n.sort_order
             FROM story_scenes s JOIN nodes n ON n.id = s.node_id
             WHERE s.number IN (SELECT value FROM json_each(:scenes))
             UNION ALL
             SELECT s.number, b.content_json, 1, b.start_ms, b.sort_order
             FROM story_scenes s JOIN nodes b ON b.parent_id = s.node_id AND b.level = 'Beat'
             WHERE s.number IN (SELECT value FROM json_each(:scenes))
             ORDER BY 1, 3, 4, 5",
        )?;
        let mut rows =
            statement.query(named_params! { ":scenes": serde_json::to_string(scenes)? })?;
        let mut contents: HashMap<u32, Vec<NodeContent>> = HashMap::new();
        while let Some(row) = rows.next()? {
            // Early projects stored `{}`; an unreadable part must not hide the rest.
            let content = serde_json::from_str(&row.get::<_, String>(1)?).unwrap_or_default();
            contents.entry(row.get(0)?).or_default().push(content);
        }
        Ok(contents)
    }

    fn either_side(&self, at: usize, contents: &HashMap<u32, Vec<NodeContent>>) -> Vec<String> {
        let describe = |scene: &Scene| {
            let own = contents.get(&scene.number).and_then(|parts| parts.first());
            let text = own
                .map(|own| own.scene_recap.clone().unwrap_or_else(|| own.notes.clone()))
                .unwrap_or_default();
            match clip(&text, 280) {
                text if text.is_empty() => scene.label(),
                text => format!("{}: {text}", scene.label()),
            }
        };
        let mut lines = Vec::new();
        if let Some(before) = at
            .checked_sub(1)
            .and_then(|rank| self.order.scenes.get(rank))
        {
            lines.push(format!("Before: {}", describe(before)));
        }
        if let Some(after) = self.order.scenes.get(at + 1) {
            lines.push(format!("Next, not happened yet: {}", describe(after)));
        }
        lines
    }

    /// The scene a timeline node belongs to: itself, or a beat's parent.
    pub fn scene_of_node(&self, node_id: &str) -> Result<Option<&Scene>, ReadError> {
        if let Some(scene) = self.order.by_node(node_id) {
            return Ok(Some(scene));
        }
        let parent: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT parent_id FROM nodes WHERE id = ?1 AND level = 'Beat'",
                [node_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(parent
            .flatten()
            .and_then(|parent| self.order.by_node(&parent)))
    }
}

/// Take lines from the least important sections until the rest fits.
fn trim(sections: &mut [Section], max_chars: usize) {
    let size = |sections: &[Section]| -> usize {
        sections
            .iter()
            .map(|section| section.render().chars().count())
            .sum()
    };
    while size(sections) > max_chars {
        let Some(longest) = sections
            .iter_mut()
            .filter(|section| !section.lines.is_empty())
            .min_by_key(|section| (section.keep, std::cmp::Reverse(section.lines.len())))
        else {
            return;
        };
        longest.lines.pop();
        longest.omitted += 1;
    }
}
