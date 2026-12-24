use eidetic_core::ai::backend::{GenerateChildrenRequest, GenerateRequest};
use eidetic_core::timeline::node::StoryLevel;
use eidetic_core::timeline::structure::SegmentType;

use crate::{ai_affect_context_prompt, ai_bible_context_prompt};

/// A structured chat prompt ready for serialization to any backend API.
pub(crate) struct ChatPrompt {
    pub system: String,
    pub user: String,
}

/// Build a chat prompt from a `GenerateRequest`.
///
/// Scenes and beats become screenplay; anything above them is an outline in prose.
pub(crate) fn build_chat_prompt(request: &GenerateRequest) -> ChatPrompt {
    if crate::scene_prompt::writes_prose(request.target_node.level) {
        return crate::scene_prompt::build(request);
    }
    ChatPrompt {
        system: build_system_message(request),
        user: build_user_message(request),
    }
}

pub(crate) fn append_script_context<'a>(
    user: &mut String,
    blocks: impl IntoIterator<Item = &'a eidetic_core::contracts::ScriptContextBlock>,
) {
    user.push_str(
        "CANONICAL SCREENPLAY CONTEXT (authored text; world interpretations require review):\n",
    );
    for block in blocks {
        let kind = block
            .block_kind
            .as_ref()
            .map(|kind| {
                format!(
                    " block_type={}",
                    crate::script_store_codec::encode_block_kind(kind)
                )
            })
            .unwrap_or_default();
        user.push_str(&format!(
            "--- document={} segment={} block={} block_revision={} segment_revision={} presentation={}..{}ms{} ---\n{}\n\n",
            block.document_id.as_str(), block.segment_id.as_str(), block.block_id.as_str(),
            block.revision_event_id.0, block.segment_revision_event_id.0,
            block.start_ms, block.end_ms, kind, block.text,
        ));
    }
}

fn build_system_message(request: &GenerateRequest) -> String {
    format!(
        "You are an experienced story editor working on {}. \
         Write a structural outline for this {} node.\n\n\
         FORMAT RULES:\n\
         - Write in clear prose, not screenplay format.\n\
         - Describe what happens narratively — key events, character dynamics, emotional beats.\n\
         - Focus on story structure and dramatic progression.\n\
         - Be specific about character actions and motivations.\n",
        request.format.describe(),
        request.target_node.level.label()
    )
}

/// Tagged arcs on one line.
pub(crate) fn append_arcs(user: &mut String, arcs: &[eidetic_core::story::arc::StoryArc]) {
    if arcs.is_empty() {
        return;
    }
    let arcs: Vec<String> = arcs
        .iter()
        .map(|arc| {
            let mut text = format!("{} ({:?})", arc.name, arc.arc_type);
            if !arc.description.is_empty() {
                text.push_str(&format!(" — {}", arc.description));
            }
            text
        })
        .collect();
    user.push_str(&format!("STORY ARCS: {}\n", arcs.join("; ")));
}

/// Retrieved reference passages and style notes.
pub(crate) fn append_style(user: &mut String, request: &GenerateRequest) {
    if !request.rag_context.is_empty() {
        user.push_str(
            "REFERENCE MATERIAL (use to inform tone, world details, and character voices):\n",
        );
        for chunk in &request.rag_context {
            user.push_str(&format!(
                "--- {} (relevance: {:.0}%) ---\n{}\n\n",
                chunk.source,
                chunk.relevance_score * 100.0,
                chunk.content,
            ));
        }
    }
    if let Some(notes) = &request.style_notes {
        user.push_str(&format!("STYLE NOTES: {notes}\n\n"));
    }
}

fn build_user_message(request: &GenerateRequest) -> String {
    let level = request.target_node.level;
    let level_name = level.label().to_lowercase();

    let mut user = format!("Write a structural outline for the following {level_name}:\n\n");
    append_arcs(&mut user, &request.tagged_arcs);

    // Node info.
    user.push_str(&format!(
        "{}: {}\n",
        level.label().to_uppercase(),
        request.target_node.name,
    ));

    // Notes — the primary content.
    user.push_str(&format!("{} NOTES:\n", level.label().to_uppercase()));
    user.push_str(&request.target_node.content.notes);
    user.push_str("\n\n");

    // Ancestor context (parent, grandparent, etc.).
    if !request.ancestor_chain.is_empty() {
        user.push_str("CONTEXT HIERARCHY:\n");
        for ancestor in &request.ancestor_chain {
            let notes = match ancestor.content.notes.as_str() {
                "" => String::new(),
                notes => format!(": {notes}"),
            };
            user.push_str(&format!(
                "- {} ({}){notes}\n",
                ancestor.name,
                ancestor.level.label()
            ));
        }
        user.push('\n');
    }

    // Sibling context (same level, same parent).
    if !request.siblings.is_empty() {
        user.push_str(&format!(
            "SIBLING {}S (other {}s at this level):\n",
            level.label().to_uppercase(),
            level_name,
        ));
        for sibling in &request.siblings {
            let text = sibling.best_text();
            let preview = match text.char_indices().nth(200) {
                Some((end, _)) => format!("{}...", &text[..end]),
                None => text.to_string(),
            };
            user.push_str(&format!("- {}: {}\n", sibling.name, preview));
        }
        user.push_str(&format!(
            "\nWrite ONLY the {} named above, not its siblings.\n\n",
            level_name
        ));
    }

    if let Some(bible_context) = &request.bible_context {
        ai_bible_context_prompt::append_bible_context(&mut user, bible_context);
    }
    if let Some(affect_context) = &request.affect_context {
        ai_affect_context_prompt::append_affect_context(&mut user, affect_context);
    }

    // The writer's passages in this scene appear once, as anchors. Repeating
    // them as context would invite a paraphrase.
    let anchors = &request.user_written_anchors;
    if let Some(blocks) = &request.script_context {
        append_script_context(
            &mut user,
            blocks
                .iter()
                .filter(|block| !anchors.iter().any(|a| a.block_id == block.block_id)),
        );
    }
    if !anchors.is_empty() {
        crate::script_gap_output::append_scene_with_gaps(&mut user, anchors);
    }

    append_style(&mut user, request);

    if !anchors.is_empty() {
        crate::script_gap_output::append_answer_format(&mut user, anchors);
    } else {
        user.push_str(&format!(
            "Write ONLY the structural outline for this {}. \
             Do not include metadata, comments, or explanations.",
            level_name
        ));
    }

    user
}

/// Build a chat prompt for decomposing a parent node into children.
///
/// Works for any level: Act → Sequences, Sequence → Scenes, Scene → Beats.
pub(crate) fn build_decompose_prompt(request: &GenerateChildrenRequest) -> ChatPrompt {
    let parent_level = request.parent_node.level;
    let child_level = request.target_child_level;
    let child_label = child_level.label().to_lowercase();

    let mut system = format!(
        "You are a story structure analyst working on {}. \
         Given a {} description, break it down into individual {}s.\n\n",
        request.format.describe(),
        parent_level.label().to_lowercase(),
        child_label,
    );

    if child_level == StoryLevel::Beat {
        system.push_str(
            "BEAT TYPES (choose the most appropriate for each):\n\
             - Setup: Establishes setting, characters, or situation\n\
             - Complication: Introduces a problem or obstacle\n\
             - Escalation: Raises stakes or tension\n\
             - Climax: Peak moment of conflict or revelation\n\
             - Resolution: Resolves the immediate conflict\n\
             - Payoff: Delivers on earlier setup\n\
             - Callback: References earlier material\n\n",
        );
    }

    // Premise → Acts: provide the episode's act structure.
    if parent_level == StoryLevel::Premise {
        if let Some(ref structure) = request.episode_structure {
            system.push_str("STRUCTURE:\n");
            system.push_str(
                "You MUST generate one act for each structural \
                             segment below. Each act's name should match the segment label. \
                             Use the durations as weight guidance.\n\n",
            );
            for seg in &structure.segments {
                let kind = match seg.segment_type {
                    SegmentType::ColdOpen => "Cold Open",
                    SegmentType::MainTitles => continue, // skip titles
                    SegmentType::Act => "Act",
                    SegmentType::CommercialBreak => continue, // skip breaks
                    SegmentType::Tag => "Tag",
                };
                let dur_sec = seg.time_range.duration_ms() / 1000;
                system.push_str(&format!(
                    "- {} \"{}\" — {} min {} sec\n",
                    kind,
                    seg.label,
                    dur_sec / 60,
                    dur_sec % 60,
                ));
            }
            system.push('\n');
        }
    }

    system.push_str(&format!(
        "RULES:\n\
         - Propose 3-7 {}s depending on complexity.\n\
         - Each {} should be a coherent unit of story.\n\
         - Outlines should be 1-2 sentences describing what happens.\n\
         - Weights represent relative duration (1.0 = normal, 0.5 = brief, 2.0 = extended).\n\
         - {}s should flow naturally from one to the next.\n\
         - Return ONLY valid JSON, no commentary.\n",
        child_label, child_label, child_label,
    ));

    if child_level == StoryLevel::Beat || child_level == StoryLevel::Scene {
        system.push_str(
            "\nFor each child, explicitly list the characters, location, and props involved.\n",
        );
    }

    let mut user = format!(
        "Break this {} into individual {}s:\n\n",
        parent_level.label().to_lowercase(),
        child_label,
    );

    // Arc context.
    if !request.tagged_arcs.is_empty() {
        user.push_str("STORY ARCS: ");
        let arc_strs: Vec<String> = request
            .tagged_arcs
            .iter()
            .map(|a| {
                let mut s = format!("{} ({:?})", a.name, a.arc_type);
                if !a.description.is_empty() {
                    s.push_str(&format!(" — {}", a.description));
                }
                s
            })
            .collect();
        user.push_str(&arc_strs.join("; "));
        user.push('\n');
    }

    // Parent info.
    user.push_str(&format!(
        "{}: {}\n",
        parent_level.label().to_uppercase(),
        request.parent_node.name,
    ));

    // Parent notes.
    user.push_str(&format!("{} NOTES:\n", parent_level.label().to_uppercase()));
    user.push_str(&request.parent_node.content.notes);
    user.push_str("\n\n");

    // Duration context.
    let duration_ms = request.parent_node.time_range.duration_ms();
    let duration_sec = duration_ms / 1000;
    user.push_str(&format!(
        "DURATION: {} seconds ({} minutes {} seconds)\n\n",
        duration_sec,
        duration_sec / 60,
        duration_sec % 60,
    ));

    if let Some(blocks) = &request.script_context {
        append_script_context(&mut user, blocks);
    }
    if let Some(bible_context) = &request.bible_context {
        ai_bible_context_prompt::append_bible_context(&mut user, bible_context);
    }
    if let Some(affect_context) = &request.affect_context {
        ai_affect_context_prompt::append_affect_context(&mut user, affect_context);
    }

    // JSON format for response.
    let beat_type_field = if child_level == StoryLevel::Beat {
        "\"beat_type\": \"<one of: Setup, Complication, Escalation, Climax, Resolution, Payoff, Callback>\",\n             "
    } else {
        ""
    };

    let entity_fields = if child_level == StoryLevel::Beat || child_level == StoryLevel::Scene {
        ",\n             \"characters\": [\"<character names present>\"],\n             \"location\": \"<scene heading or null if unchanged>\",\n             \"props\": [\"<props characters interact with>\"]"
    } else {
        ""
    };

    user.push_str(&format!(
        "Respond with a JSON array of {}s:\n\
         ```json\n\
         [\n\
           {{\n\
             \"name\": \"<short descriptive name>\",\n\
             {}\
             \"outline\": \"<1-2 sentence description>\",\n\
             \"weight\": <relative duration, e.g. 1.0>{}\n\
           }}\n\
         ]\n\
         ```",
        child_label, beat_type_field, entity_fields,
    ));

    ChatPrompt { system, user }
}

#[cfg(test)]
mod tests {
    use eidetic_core::Template;
    use eidetic_core::contracts::{
        AffectConfidence, AffectProjection, AffectProvenance, AffectTarget, AffectValue,
        AffectValueId, Arousal, EmotionalIntensity, MoodLabel, ProjectionEnvelope, Valence,
    };

    use super::*;

    #[test]
    fn long_sibling_notes_are_shortened_between_characters() {
        let project = Template::MultiCam.build_project("Sibling preview");
        let node_id = project.timeline.nodes[0].id;
        let mut request = eidetic_core::ai::prompt::build_generate_request(&project, node_id)
            .expect("generate request");
        let mut sibling = request.target_node.clone();
        sibling.id = eidetic_core::timeline::node::NodeId(uuid::Uuid::new_v4());
        sibling.content.content.clear();
        // Byte 200 falls inside a three-byte character.
        sibling.content.notes = "雨".repeat(201);
        request.siblings = vec![sibling];

        let prompt = build_chat_prompt(&request);

        assert!(prompt.user.contains(&format!(": {}...", "雨".repeat(200))));
        assert!(!prompt.user.contains(&"雨".repeat(201)));
    }

    #[test]
    fn chat_prompt_includes_affect_constraints() {
        let project = Template::MultiCam.build_project("Affect Prompt Test");
        let node_id = project.timeline.nodes[0].id;
        let mut request = eidetic_core::ai::prompt::build_generate_request(&project, node_id)
            .expect("generate request");
        request.affect_context = Some(ProjectionEnvelope::initial(AffectProjection {
            target: AffectTarget::TimelineNode { node_id },
            values: vec![AffectValue {
                id: AffectValueId::new(),
                target: AffectTarget::TimelineNode { node_id },
                valence: Valence::new(-250).unwrap(),
                arousal: Arousal::new(650).unwrap(),
                intensity: EmotionalIntensity::new(700).unwrap(),
                confidence: AffectConfidence::new(900).unwrap(),
                mood_labels: vec![MoodLabel::new("uneasy").unwrap()],
                provenance: AffectProvenance::UserAuthored,
                rationale: Some("Opening mood".to_string()),
            }],
        }));

        let prompt = build_chat_prompt(&request);

        assert!(prompt.user.contains("AFFECT CONSTRAINTS"));
        assert!(prompt.user.contains("mood: uneasy"));
        assert!(prompt.user.contains("valence: -250"));
    }
}
