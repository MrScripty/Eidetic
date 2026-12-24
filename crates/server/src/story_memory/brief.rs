//! Everything a writer needs before a scene is written: as one answer of a fixed
//! size for an agent with tools, and in parts for the prompt that asks for prose.
use std::collections::{HashMap, HashSet};

use eidetic_core::ai::backend::{StoryBrief, StoryBriefLine, StoryBriefSection};
use eidetic_core::contracts::{BibleGraphNodeId, StoryFactKind, StoryFactSource, StoryReliance};
use eidetic_core::timeline::node::{NodeContent, NodeId};
use rusqlite::{OptionalExtension, named_params};

use super::facts::{self, Fact, Select};
use super::names::Entry;
use super::order::Scene;
use super::read::{Answer, Memory, ReadError, later_heading, settled_at};
use super::render::{clip, fact_line, statement};
use crate::history_store::HistoryStoreError;

/// Hard limit on a brief, about 1,500 tokens.
pub(crate) const BRIEF_CHARS: usize = 6_000;
/// Most entries an agent's brief covers. The prose prompt covers all of them and
/// leaves size to its own budget.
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

/// One scene as story memory knows it, read once for either form of the brief.
struct SceneFacts<'m> {
    /// Notes and text of this scene and the ones either side.
    contents: HashMap<u32, Vec<NodeContent>>,
    script: Vec<super::script::ScriptLine>,
    entries: Vec<&'m Entry>,
    ids: Vec<String>,
    starting: Vec<Fact>,
    /// True as the scene begins, most relevant first.
    current: Vec<Fact>,
    /// Beliefs the facts contradict, with the fact that does.
    wrong: HashMap<u32, u32>,
    settled: HashSet<String>,
    later: Vec<Fact>,
    waiting: Vec<Fact>,
}

fn of_minds(fact: &Fact) -> bool {
    fact.holder.is_some() || fact.kind == StoryFactKind::Knows
}

fn is_wrong(wrong: &HashMap<u32, u32>, fact: &Fact) -> String {
    wrong
        .get(&fact.number)
        .map(|truth| format!(" - wrong, see F{truth}"))
        .unwrap_or_default()
}

fn undecided(fact: &Fact) -> String {
    format!(
        "{}{}",
        statement(fact),
        fact.disputes
            .map(|other| format!(" - disagrees with F{other}"))
            .unwrap_or_default()
    )
}

const WAITING: &str = "Waiting for the writer to decide, so don't rely on either:";
const EITHER_SIDE: &str = "Scenes either side, in story order:";

impl<'c> Memory<'c> {
    fn scene_facts(&self, scene: &Scene, most: usize) -> Result<SceneFacts<'_>, ReadError> {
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
        let script = self
            .lines(&[scene.number])?
            .remove(&scene.number)
            .unwrap_or_default();
        let starting = facts::starting_in(self.conn, scene.number)?;
        let own = contents
            .get(&scene.number)
            .map_or(&[][..], |own| own.as_slice());
        let mut present = self.people_and_things(scene, own, &script, &starting)?;
        present.truncate(most);
        let entries = present;
        let ids: Vec<String> = entries.iter().map(|entry| entry.id.clone()).collect();
        let mut current = facts::current(self.conn, &self.order, at, &Select::About(&ids))?;
        let wrong = self.wrong_beliefs(&current, at)?;
        let settled = settled_at(&current);
        self.sort_for(&mut current, &ids);
        let later = facts::later(self.conn, &self.order, at, &Select::About(&ids))?;
        let waiting = facts::questions(self.conn)?
            .into_iter()
            .filter(|fact| fact.named().any(|named| ids.contains(&named.node_id)))
            .collect();
        Ok(SceneFacts {
            contents,
            script,
            entries,
            ids,
            starting,
            current,
            wrong,
            settled,
            later,
            waiting,
        })
    }

    /// `Where: ...` and `In this scene: ...`
    fn present(entries: &[&Entry]) -> String {
        if entries.is_empty() {
            return "No bible entry is named in this scene yet, so no facts are listed.\n".into();
        }
        let names = |place: bool| {
            entries
                .iter()
                .filter(|entry| (entry.schema == "location") == place)
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        [("Where", names(true)), ("In this scene", names(false))]
            .into_iter()
            .filter(|(_, names)| !names.is_empty())
            .map(|(label, names)| format!("{label}: {names}\n"))
            .collect()
    }

    /// The brief for the prompt that asks for a scene's or beat's prose. It leaves
    /// out what that prompt already holds: the target's own notes and the
    /// writer's lines. The writer's facts are marked to stay whatever the size.
    /// Also returns every bible entry its facts name.
    pub fn prose_brief(
        &self,
        scene: &Scene,
        target: NodeId,
    ) -> Result<(StoryBrief, Vec<BibleGraphNodeId>), ReadError> {
        let at = self.rank(scene);
        let known = self.scene_facts(scene, usize::MAX)?;
        let of_scene = target.0.to_string() == scene.node_id;
        let true_now: HashSet<u32> = known.current.iter().map(|fact| fact.number).collect();
        let line = |fact: &Fact| StoryBriefLine {
            text: fact_line(fact) + &is_wrong(&known.wrong, fact),
            fact: Some(fact.number),
            given: true_now.contains(&fact.number),
            fixed: fact.source == StoryFactSource::Writer,
        };
        let plain = |text: String, fixed: bool| StoryBriefLine {
            text,
            fact: None,
            given: false,
            fixed,
        };
        // At most `max` of the AI's facts, and every one of the writer's.
        let facts = |heading: &str, keep: u8, max: usize, facts: Vec<&Fact>| {
            let total = facts.len();
            let mut of_ai = 0;
            let lines: Vec<StoryBriefLine> = facts
                .into_iter()
                .map(line)
                .filter(|line| {
                    of_ai += usize::from(!line.fixed);
                    line.fixed || of_ai <= max
                })
                .collect();
            StoryBriefSection {
                heading: heading.into(),
                omitted: total - lines.len(),
                lines,
                keep,
            }
        };
        let texts = |heading: String, keep: u8, lines: Vec<StoryBriefLine>| StoryBriefSection {
            heading,
            lines,
            omitted: 0,
            keep,
        };
        let now = |wanted: &dyn Fn(&Fact) -> bool| {
            known
                .current
                .iter()
                .filter(|fact| wanted(fact))
                .collect::<Vec<_>>()
        };
        let ties = |fact: &Fact| fact.kind == StoryFactKind::Relationship;
        let aims = |fact: &Fact| fact.kind == StoryFactKind::Goal;
        let (of_writer, of_ai): (Vec<&Fact>, Vec<&Fact>) = known
            .starting
            .iter()
            .partition(|fact| fact.source == StoryFactSource::Writer);
        let beats = known
            .contents
            .get(&scene.number)
            .into_iter()
            .flat_map(|own| own.iter().skip(1))
            .map(|beat| beat.notes.trim_end())
            .filter(|notes| of_scene && !notes.is_empty())
            .map(|notes| plain(format!("- {notes}"), true))
            .collect();
        let sections = vec![
            texts(
                "The writer's notes on its beats, in order:".into(),
                9,
                beats,
            ),
            facts("This scene must set (writer):", 9, 0, of_writer),
            facts("Already planned for this scene (AI):", 5, 10, of_ai),
            facts(
                "True as this scene begins:",
                7,
                24,
                now(&|fact| !of_minds(fact) && !ties(fact) && !aims(fact)),
            ),
            facts(
                "Who knows, believes or claims what:",
                6,
                10,
                now(&|fact| of_minds(fact)),
            ),
            facts(
                "Relationships:",
                5,
                8,
                now(&|fact| !of_minds(fact) && ties(fact)),
            ),
            facts("Goals:", 5, 8, now(&|fact| !of_minds(fact) && aims(fact))),
            texts(
                WAITING.into(),
                7,
                known
                    .waiting
                    .iter()
                    .map(|fact| plain(undecided(fact), true))
                    .collect(),
            ),
            texts(
                later_heading(scene),
                6,
                self.later_lines(
                    known.later.clone(),
                    &known.settled,
                    scene.number,
                    LATER_FACTS,
                )
                .into_iter()
                .map(|text| plain(text, false))
                .collect(),
            ),
            texts(
                EITHER_SIDE.into(),
                4,
                self.either_side(at, &known.contents)
                    .into_iter()
                    .map(|text| plain(text, false))
                    .collect(),
            ),
        ];
        let id = |id: &String| {
            BibleGraphNodeId::new(id)
                .map_err(|error| HistoryStoreError::InvalidId(error.to_string()))
        };
        let node = |scene: &Scene| {
            uuid::Uuid::parse_str(&scene.node_id)
                .map(NodeId)
                .map_err(|error| HistoryStoreError::InvalidId(error.to_string()))
        };
        let named = [at.checked_sub(1), Some(at + 1)]
            .into_iter()
            .flatten()
            .filter_map(|rank| self.order.scenes.get(rank))
            .chain(
                scene
                    .screen
                    .checked_sub(1)
                    .and_then(|screen| self.order.on_screen(screen)),
            );
        let mut scene_titles: Vec<(NodeId, String)> = Vec::new();
        for named in named {
            let titled = (node(named)?, named.title.clone());
            if !scene_titles.contains(&titled) {
                scene_titles.push(titled);
            }
        }
        // Everyone the lines above can name, for the receipt of those names.
        let mut mentioned: Vec<BibleGraphNodeId> = Vec::new();
        for named in [
            &known.starting,
            &known.current,
            &known.later,
            &known.waiting,
        ]
        .into_iter()
        .flatten()
        .flat_map(Fact::named)
        {
            let id = id(&named.node_id)?;
            if !mentioned.contains(&id) {
                mentioned.push(id);
            }
        }
        let brief = StoryBrief {
            scene: node(scene)?,
            opening: format!(
                "This is S{}. {}\n{}",
                scene.number,
                self.when(scene, at),
                Self::present(&known.entries)
            ),
            sections,
            scene_titles,
            reliance: StoryReliance {
                entries: known.ids.iter().map(id).collect::<Result<_, _>>()?,
                about_entries: super::plan::relied_on(
                    self.conn,
                    &self.order,
                    scene.number,
                    &known.ids,
                )?
                .iter()
                .map(super::plan::stamp)
                .collect(),
                looked_up: Vec::new(),
            },
        };
        Ok((brief, mentioned))
    }

    pub fn scene_brief(&self, given: &str) -> Result<Answer, ReadError> {
        let scene = self.scene(given)?;
        let at = self.rank(scene);
        let SceneFacts {
            contents,
            script,
            entries,
            ids,
            starting,
            current,
            wrong,
            settled,
            later,
            waiting,
        } = self.scene_facts(scene, ENTRIES)?;
        let empty = Vec::new();
        let own = contents.get(&scene.number).unwrap_or(&empty);
        let head = format!(
            "{}\n{}\n{}",
            scene.label(),
            self.when(scene, at),
            Self::present(&entries)
        );

        let group = |wanted: &dyn Fn(&Fact) -> bool| {
            current
                .iter()
                .filter(|fact| wanted(fact))
                .collect::<Vec<_>>()
        };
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
                &group(&|fact| !of_minds(fact) && !ties(fact) && !aims(fact)),
                24,
                |_| String::new(),
            ),
            Section::new("Who knows, believes or claims what:", 6, 0, ASK).facts(
                &group(&of_minds),
                10,
                |fact| is_wrong(&wrong, fact),
            ),
            Section::new("Relationships:", 5, 0, ASK).facts(
                &group(&|fact| !of_minds(fact) && ties(fact)),
                8,
                |_| String::new(),
            ),
            Section::new("Goals:", 5, 0, ASK).facts(
                &group(&|fact| !of_minds(fact) && aims(fact)),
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
            Section::new(WAITING, 4, 0, "").text(waiting.iter().take(4).map(undecided)),
            Section::new(EITHER_SIDE, 4, 0, "").text(self.either_side(at, &contents)),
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
            if !entries.contains(&entry) {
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
            let text = own.map(|own| own.notes.clone()).unwrap_or_default();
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
