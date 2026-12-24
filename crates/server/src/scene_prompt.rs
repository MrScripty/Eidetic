//! The prompt that asks for a scene's or beat's prose, and the one size budget
//! that everything in it shares.
//!
//! Each thing the scene must respect is in it once: the target's notes, the
//! writer's passages, and the story memory brief. Whatever is left out for size
//! is removed from the request too, so its receipts say what was really sent.
use eidetic_core::ai::backend::{GenerateRequest, StoryBriefLine, StoryBriefSection};
use eidetic_core::contracts::{
    AiBibleContextField, AiBibleContextNode, FieldValue, ScriptContextBlock,
};
use eidetic_core::timeline::node::StoryLevel;
use eidetic_core::timeline::timing::TimeRange;

use crate::ai_affect_context_prompt::append_affect_context;
use crate::prompt_format::{ChatPrompt, append_arcs, append_style};
use crate::script_gap_output::{append_answer_format, append_scene_with_gaps};
use crate::state::AiConfig;
use crate::story_memory::plan::PlannedScene;

pub(crate) fn writes_prose(level: StoryLevel) -> bool {
    matches!(level, StoryLevel::Scene | StoryLevel::Beat)
}

/// A careful token estimate: three characters each for ASCII, and one token for
/// any other character. Real tokenizers differ, so it leans towards too many.
pub(crate) fn cost(text: &str) -> usize {
    let ascii = text.bytes().filter(u8::is_ascii).count();
    ascii.div_ceil(3) + text.chars().filter(|c| !c.is_ascii()).count()
}

/// Tokens the prompt may use: the model's context without the room its answer
/// needs, and a little for the chat template and a retry's extra line. A larger
/// answer than half the context cannot be meant, so it never takes more.
pub(crate) fn budget(config: &AiConfig) -> usize {
    config
        .context_tokens
        .saturating_sub(config.max_tokens.min(config.context_tokens / 2))
        .saturating_sub(256)
}

/// Build the prompt, leaving out the least relevant context until it fits. The
/// writer's passages and facts and the scene's notes are never left out, so a
/// scene that has too many of those is refused with the reason.
pub(crate) fn fit(request: &mut GenerateRequest, budget: usize) -> Result<ChatPrompt, String> {
    let prompt = loop {
        let prompt = build(request);
        let size = cost(&prompt.system) + cost(&prompt.user);
        if size <= budget {
            break prompt;
        }
        if !leave_one_out(request) {
            return Err(format!(
                "This scene's notes, your own lines and what the story has already settled come to about {size} tokens, and the model has room for {budget}. Split the scene, or use a model that reads more at once."
            ));
        }
    };
    keep_receipts_of(request, &prompt.user);
    Ok(prompt)
}

fn is_before(block: &ScriptContextBlock, range: TimeRange) -> bool {
    block.end_ms <= range.start_ms
}

fn is_after(block: &ScriptContextBlock, range: TimeRange) -> bool {
    block.start_ms >= range.end_ms
}

fn is_within(block: &ScriptContextBlock, range: TimeRange) -> bool {
    !is_before(block, range) && !is_after(block, range)
}

type Side = fn(&ScriptContextBlock, TimeRange) -> bool;

/// Remove the least relevant thing left. The order is the policy.
fn leave_one_out(request: &mut GenerateRequest) -> bool {
    request.rag_context.pop().is_some()
        || drop_far_segment(request, is_after)
        || drop_far_segment(request, is_before)
        || request.siblings.pop().is_some()
        || drop_bible_line(request)
        || drop_brief_line(request, 4)
        || drop_block(request, is_after)
        || drop_brief_line(request, 5)
        || drop_block(request, is_before)
        || drop_brief_line(request, 7)
        || drop_outer_ancestor(request)
}

/// With script from two scenes on one side, drop the one further away.
fn drop_far_segment(request: &mut GenerateRequest, side: Side) -> bool {
    let range = request.target_node.time_range;
    let Some(blocks) = &mut request.script_context else {
        return false;
    };
    let on_side: Vec<&ScriptContextBlock> =
        blocks.iter().filter(|block| side(block, range)).collect();
    let (Some(first), Some(last)) = (on_side.first(), on_side.last()) else {
        return false;
    };
    if first.segment_id == last.segment_id {
        return false;
    }
    let far = if is_after(first, range) { last } else { first }
        .segment_id
        .clone();
    blocks.retain(|block| block.segment_id != far);
    true
}

/// Shorten the nearest scene from its far end.
fn drop_block(request: &mut GenerateRequest, side: Side) -> bool {
    let range = request.target_node.time_range;
    let Some(blocks) = &mut request.script_context else {
        return false;
    };
    let mut on_side = (0..blocks.len()).filter(|index| side(&blocks[*index], range));
    let far = match on_side.next() {
        Some(first) if is_after(&blocks[first], range) => on_side.next_back().or(Some(first)),
        first => first,
    };
    far.map(|index| blocks.remove(index)).is_some()
}

fn drop_bible_line(request: &mut GenerateRequest) -> bool {
    let Some(bible) = &mut request.bible_context else {
        return false;
    };
    let nodes = &mut bible.payload.nodes;
    nodes
        .iter_mut()
        .rev()
        .any(|node| node.outgoing_edges.pop().is_some() || node.incoming_edges.pop().is_some())
        || nodes.iter_mut().rev().any(|node| {
            node.fields.pop().is_some()
                || node.snapshots.pop().is_some()
                || node.unresolved_timed_fields.pop().is_some()
        })
}

/// Drop the last line that is not the writer's from the least important section
/// up to `keep`.
fn drop_brief_line(request: &mut GenerateRequest, keep: u8) -> bool {
    let Some(brief) = &mut request.story_brief else {
        return false;
    };
    let spare = |section: &StoryBriefSection| section.lines.iter().rposition(|line| !line.fixed);
    let section = brief
        .sections
        .iter_mut()
        .filter(|section| section.keep <= keep && spare(section).is_some())
        .min_by_key(|section| (section.keep, std::cmp::Reverse(section.lines.len())));
    let Some(section) = section else {
        return false;
    };
    if let Some(index) = spare(section) {
        section.lines.remove(index);
        section.omitted += 1;
    }
    true
}

/// A beat's own scene stays: its notes are the scene's notes.
fn drop_outer_ancestor(request: &mut GenerateRequest) -> bool {
    let outer = request
        .ancestor_chain
        .last()
        .is_some_and(|node| node.level != StoryLevel::Scene);
    outer && request.ancestor_chain.pop().is_some()
}

/// Receipts are captured before the size is known. Keep those of what was sent.
fn keep_receipts_of(request: &mut GenerateRequest, sent: &str) {
    if let Some(bible) = &request.bible_context {
        let nodes = &bible.payload.nodes;
        if let Some(inputs) = &mut request.bible_inputs {
            inputs.retain(|input| {
                nodes.iter().any(|node| {
                    node.node_id == input.node_id
                        && node.fields.iter().any(|field| {
                            field.part_key == input.part_key && field.field_key == input.field_key
                        })
                })
            });
        }
        if let Some(inputs) = &mut request.bible_relationship_inputs {
            inputs.retain(|input| edges(nodes).any(|edge| edge.edge_id == input.edge.edge_id));
        }
    }
    if let Some(names) = &mut request.bible_node_name_inputs {
        names.retain(|input| sent.contains(&input.name));
    }
    let ancestors = &request.ancestor_chain;
    if let Some(notes) = &mut request.ancestor_notes_inputs {
        notes.retain(|input| ancestors.iter().any(|node| node.id == input.node_id));
    }
    let brief = brief_text(request);
    let titles = request
        .story_brief
        .as_ref()
        .map(|brief| &brief.scene_titles);
    let nodes = std::iter::once(&request.target_node)
        .chain(ancestors)
        .chain(&request.siblings);
    let mut shown: Vec<_> = nodes.map(|node| node.id).collect();
    shown.extend(
        titles
            .into_iter()
            .flatten()
            .filter(|(_, title)| brief.contains(title))
            .map(|(id, _)| *id),
    );
    if let Some(inputs) = &mut request.timeline_title_inputs {
        inputs.retain(|input| shown.contains(&input.node_id));
    }
}

/// Tell the prose what was planned. What the replaced draft alone had said is
/// taken out, because saving this scene retires it.
pub(crate) fn add_plan(request: &mut GenerateRequest, planned: &PlannedScene) {
    let Some(brief) = &mut request.story_brief else {
        return;
    };
    for section in &mut brief.sections {
        section.lines.retain(|line| {
            line.fact
                .is_none_or(|fact| !planned.plan.retires.contains(&fact))
        });
    }
    let section = |heading: &str, lines: &[String]| StoryBriefSection {
        heading: heading.into(),
        lines: lines
            .iter()
            .map(|text| StoryBriefLine {
                text: format!("- {text}"),
                fact: None,
                given: false,
                fixed: true,
            })
            .collect(),
        omitted: 0,
        keep: 9,
    };
    brief.sections.push(section(
        "What this scene settles. Make each of these true on the page:",
        &planned.settles,
    ));
    brief.sections.push(section(
        "Not decided. The writer will be asked, so write none of these as true:",
        &planned.leave_out,
    ));
}

/// Facts shown as true, for the scene's receipt.
pub(crate) fn given(request: &GenerateRequest) -> Vec<u32> {
    request
        .story_brief
        .iter()
        .flat_map(|brief| &brief.sections)
        .flat_map(|section| &section.lines)
        .filter(|line| line.given)
        .filter_map(|line| line.fact)
        .collect()
}

/// The story memory part of the prompt, exactly as sent.
pub(crate) fn brief_text(request: &GenerateRequest) -> String {
    let Some(brief) = &request.story_brief else {
        return String::new();
    };
    let mut text = brief.opening.trim_end().to_owned();
    text.push('\n');
    for section in &brief.sections {
        if section.lines.is_empty() {
            continue;
        }
        text.push_str(&format!("\n{}\n", section.heading));
        for line in &section.lines {
            text.push_str(&line.text);
            text.push('\n');
        }
        if section.omitted > 0 {
            text.push_str(&format!("({} more left out for length)\n", section.omitted));
        }
    }
    let bible = bible_lines(request);
    if !bible.is_empty() {
        text.push_str("\nFrom the story bible:\n");
        text.push_str(&bible.join("\n"));
        text.push('\n');
    }
    text
}

fn edges(
    nodes: &[AiBibleContextNode],
) -> impl Iterator<Item = &eidetic_core::contracts::AiBibleContextEdge> {
    nodes
        .iter()
        .flat_map(|node| node.outgoing_edges.iter().chain(&node.incoming_edges))
}

fn bible_lines(request: &GenerateRequest) -> Vec<String> {
    let Some(bible) = &request.bible_context else {
        return Vec::new();
    };
    let nodes = &bible.payload.nodes;
    let mut lines = Vec::new();
    for node in nodes {
        let field = |field: &AiBibleContextField| {
            format!(
                "{}, {}: {}",
                node.name,
                field.field_key.as_str().replace('_', " "),
                value(&field.value)
            )
        };
        for baseline in &node.fields {
            let varies = node.unresolved_timed_fields.iter().any(|timed| {
                timed.part_key == baseline.part_key && timed.field_key == baseline.field_key
            });
            lines.push(
                field(baseline)
                    + if varies {
                        " (starting value; it changes at a time not tied to a scene)"
                    } else {
                        ""
                    },
            );
        }
        for snapshot in &node.snapshots {
            lines.extend(
                snapshot
                    .fields
                    .iter()
                    .map(|timed| format!("{} ({})", field(timed), snapshot.label)),
            );
        }
        for timed in &node.unresolved_timed_fields {
            let has_start = node.fields.iter().any(|field| {
                field.part_key == timed.part_key && field.field_key == timed.field_key
            });
            if !has_start {
                lines.push(format!(
                    "{}, {}: changes at a time not tied to a scene, so don't state it",
                    node.name,
                    timed.field_key.as_str().replace('_', " ")
                ));
            }
        }
    }
    let name = |id: &eidetic_core::contracts::BibleGraphNodeId| {
        nodes
            .iter()
            .find(|node| node.node_id == *id)
            .map_or("someone", |node| node.name.as_str())
    };
    let mut seen = Vec::new();
    for edge in edges(nodes) {
        if !seen.contains(&&edge.edge_id) {
            seen.push(&edge.edge_id);
            lines.push(format!(
                "{} - {} - {} (no dates given)",
                name(&edge.from_node_id),
                edge.label,
                name(&edge.to_node_id)
            ));
        }
    }
    lines
}

fn value(value: &FieldValue) -> String {
    match value {
        FieldValue::Text(text) | FieldValue::AssetRef(text) => text.trim().to_owned(),
        FieldValue::Integer(number) => number.to_string(),
        FieldValue::Number(number) => number.to_string(),
        FieldValue::Bool(true) => "yes".into(),
        FieldValue::Bool(false) => "no".into(),
        FieldValue::ObjectRef { id, .. } => id.clone(),
    }
}

pub(crate) fn build(request: &GenerateRequest) -> ChatPrompt {
    ChatPrompt {
        system: system(request),
        user: user(request),
    }
}

fn system(request: &GenerateRequest) -> String {
    let level = request.target_node.level.label().to_lowercase();
    let budget = TimeRange {
        start_ms: 0,
        end_ms: request.time_budget_ms,
    }
    .page_budget_instruction();
    let counting = if request.user_written_anchors.is_empty() {
        ""
    } else {
        " in total, counting the passages the writer has already written"
    };
    format!(
        "You are an experienced screenwriter writing one {level} of {}. \
         Write in standard screenplay format.\n\n\
         FORMAT RULES:\n\
         - Scene headings: INT. or EXT. followed by LOCATION - TIME OF DAY (in ALL CAPS)\n\
         - Action lines: present tense, vivid but concise\n\
         - Character names: ALL CAPS, centered above their dialogue\n\
         - Parentheticals: in (parentheses) below character name, only when absolutely necessary\n\
         - Dialogue: natural, character-specific speech patterns\n\
         - Transitions: CUT TO:, SMASH CUT TO:, etc. (use sparingly)\n\n\
         PAGE BUDGET:\nThis {level} should be {budget}{counting}. \
         Do not significantly exceed or fall short of this target.\n",
        request.format.describe()
    )
}

fn user(request: &GenerateRequest) -> String {
    let target = &request.target_node;
    let level = target.level.label();
    let mut user = format!(
        "Write the screenplay for the following {}:\n\n",
        level.to_lowercase()
    );
    append_arcs(&mut user, &request.tagged_arcs);
    user.push_str(&format!("{}: {}\n", level.to_uppercase(), target.name));
    if let Some(beat_type) = &target.beat_type {
        user.push_str(&format!("BEAT TYPE: {beat_type:?}\n"));
    }
    let notes = &target.content.notes;
    if notes.trim().is_empty() {
        user.push_str(&format!(
            "The writer left no note for this {}. Take what happens from their own lines below, and don't add a turn the story hasn't prepared.\n\n",
            level.to_lowercase()
        ));
    } else {
        user.push_str(&format!("{} NOTES:\n{notes}\n\n", level.to_uppercase()));
    }
    if !request.ancestor_chain.is_empty() {
        user.push_str("WHERE IT BELONGS:\n");
        for ancestor in &request.ancestor_chain {
            user.push_str(&format!("- {} ({})", ancestor.name, ancestor.level.label()));
            append_note(&mut user, &ancestor.content.notes);
        }
        user.push('\n');
    }
    if !request.siblings.is_empty() {
        user.push_str(&format!(
            "OTHER {}S IN THE SAME PART (not yours to write):\n",
            level.to_uppercase()
        ));
        for sibling in &request.siblings {
            let notes = &sibling.content.notes;
            let notes = match notes.char_indices().nth(200) {
                Some((end, _)) => format!("{}...", &notes[..end]),
                None => notes.clone(),
            };
            user.push_str(&format!("- {}", sibling.name));
            append_note(&mut user, &notes);
        }
        user.push('\n');
    }
    let brief = brief_text(request);
    if !brief.is_empty() {
        user.push_str(&format!(
            "WHAT THE STORY HAS SETTLED (do not contradict it; facts marked writer are the writer's own):\n{brief}\n"
        ));
    }
    if let Some(affect) = &request.affect_context {
        append_affect_context(&mut user, affect);
    }
    append_script(&mut user, request);
    let anchors = &request.user_written_anchors;
    if !anchors.is_empty() {
        append_scene_with_gaps(&mut user, anchors);
    }
    append_style(&mut user, request);
    if anchors.is_empty() {
        user.push_str(&format!(
            "Write ONLY the screenplay text for this {}. \
             Do not include metadata, comments, or explanations.",
            level.to_lowercase()
        ));
    } else {
        append_answer_format(&mut user, anchors);
    }
    user
}

/// `: the note`, or nothing for a part that has none.
fn append_note(user: &mut String, notes: &str) {
    if !notes.trim().is_empty() {
        user.push_str(": ");
        user.push_str(notes);
    }
    user.push('\n');
}

/// Saved script around the target, without ids: the receipts hold those. The
/// writer's passages in the target are shown once, as anchors.
fn append_script(user: &mut String, request: &GenerateRequest) {
    let range = request.target_node.time_range;
    let blocks: Vec<&ScriptContextBlock> = request
        .script_context
        .iter()
        .flatten()
        .filter(|block| {
            !request
                .user_written_anchors
                .iter()
                .any(|anchor| anchor.block_id == block.block_id)
        })
        .collect();
    let sides: [(&str, Side); 3] = [
        (
            "SCRIPT SHOWN JUST BEFORE (already written; carry on from it):",
            is_before,
        ),
        ("SCRIPT ALREADY IN THIS PART OF THE STORY:", is_within),
        (
            "SCRIPT SHOWN JUST AFTER (already written; lead into it):",
            is_after,
        ),
    ];
    for (heading, side) in sides {
        let mut segment = None;
        for block in blocks.iter().filter(|block| side(block, range)) {
            match segment {
                None => user.push_str(&format!("{heading}\n")),
                Some(id) if id != &block.segment_id => user.push_str("---\n"),
                Some(_) => {}
            }
            segment = Some(&block.segment_id);
            user.push_str(&block.text);
            if !block.text.ends_with('\n') {
                user.push('\n');
            }
        }
        if segment.is_some() {
            user.push('\n');
        }
    }
}
