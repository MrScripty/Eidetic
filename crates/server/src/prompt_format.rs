use eidetic_core::ai::backend::{GenerateChildrenRequest, GenerateRequest};
use eidetic_core::timeline::node::StoryLevel;
use eidetic_core::timeline::structure::SegmentType;
use eidetic_core::timeline::timing::TimeRange;

use crate::{ai_affect_context_prompt, ai_bible_context_prompt};

/// A structured chat prompt ready for serialization to any backend API.
pub(crate) struct ChatPrompt {
    pub system: String,
    pub user: String,
}

/// Build a chat prompt from a `GenerateRequest`.
///
/// Works for any hierarchy level — adapts instructions based on the target
/// node's level (Beat → screenplay format, higher levels → structural outline).
pub(crate) fn build_chat_prompt(request: &GenerateRequest) -> ChatPrompt {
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
    let level = request.target_node.level;

    let mut system = if level == StoryLevel::Beat {
        String::from(
            "You are an experienced TV screenwriter writing a 30-minute comedy/drama episode. \
             Write in standard screenplay format.\n\n\
             FORMAT RULES:\n\
             - Scene headings: INT. or EXT. followed by LOCATION - TIME OF DAY (in ALL CAPS)\n\
             - Action lines: present tense, vivid but concise\n\
             - Character names: ALL CAPS, centered above their dialogue\n\
             - Parentheticals: in (parentheses) below character name, only when absolutely necessary\n\
             - Dialogue: natural, character-specific speech patterns\n\
             - Transitions: CUT TO:, SMASH CUT TO:, etc. (use sparingly)\n",
        )
    } else {
        format!(
            "You are an experienced TV story editor working on a 30-minute comedy/drama episode. \
             Write a structural outline for this {} node.\n\n\
             FORMAT RULES:\n\
             - Write in clear prose, not screenplay format.\n\
             - Describe what happens narratively — key events, character dynamics, emotional beats.\n\
             - Focus on story structure and dramatic progression.\n\
             - Be specific about character actions and motivations.\n",
            level.label()
        )
    };

    // Page budget (only for Beat level).
    if level == StoryLevel::Beat {
        let time_range = TimeRange {
            start_ms: 0,
            end_ms: request.time_budget_ms,
        };
        system.push_str(&format!(
            "\nPAGE BUDGET:\nThis beat should be {}{}. \
             Do not significantly exceed or fall short of this target.\n",
            time_range.page_budget_instruction(),
            if request.user_written_anchors.is_empty() {
                ""
            } else {
                " in total, counting the passages the writer has already written"
            },
        ));
    }

    system
}

fn build_user_message(request: &GenerateRequest) -> String {
    let level = request.target_node.level;
    let level_name = level.label().to_lowercase();

    let mut user = if level == StoryLevel::Beat {
        String::from("Write the screenplay for the following beat:\n\n")
    } else {
        format!(
            "Write a structural outline for the following {}:\n\n",
            level_name
        )
    };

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

    // Node info.
    user.push_str(&format!(
        "{}: {}\n",
        level.label().to_uppercase(),
        request.target_node.name,
    ));
    if let Some(ref bt) = request.target_node.beat_type {
        user.push_str(&format!("BEAT TYPE: {:?}\n", bt));
    }

    // Notes — the primary content.
    user.push_str(&format!("{} NOTES:\n", level.label().to_uppercase()));
    user.push_str(&request.target_node.content.notes);
    user.push_str("\n\n");

    // Ancestor context (parent, grandparent, etc.).
    if !request.ancestor_chain.is_empty() {
        user.push_str("CONTEXT HIERARCHY:\n");
        for ancestor in &request.ancestor_chain {
            user.push_str(&format!(
                "- {} ({}): {}\n",
                ancestor.name,
                ancestor.level.label(),
                if ancestor.content.notes.is_empty() {
                    "[no notes]"
                } else {
                    &ancestor.content.notes
                },
            ));
        }
        user.push('\n');
    }

    // Sibling context (same level, same parent).
    if !request.siblings.is_empty() {
        user.push_str(&format!(
            "SIBLING {}S (other {}s at this level — you are writing one of these):\n",
            level.label().to_uppercase(),
            level_name,
        ));
        for sibling in &request.siblings {
            let marker = if sibling.id == request.target_node.id {
                " ← YOU ARE HERE"
            } else {
                ""
            };
            let text = sibling.best_text();
            let preview = match text.char_indices().nth(200) {
                Some((end, _)) => format!("{}...", &text[..end]),
                None => text.to_string(),
            };
            user.push_str(&format!("- {}: {}{}\n", sibling.name, preview, marker));
        }
        user.push_str(&format!(
            "\nWrite ONLY the {} marked above. Stay focused.\n\n",
            level_name
        ));
    }

    // Cross-node continuity recaps.
    if !request.surrounding_context.preceding_recaps.is_empty() {
        user.push_str(
            "CONTINUITY CONTEXT — Recaps from preceding nodes across all storylines.\n\
             THESE ARE ESTABLISHED FACTS. Your output must not contradict them:\n\n",
        );
        for entry in &request.surrounding_context.preceding_recaps {
            user.push_str(&format!(
                "--- {} / {} ---\n{}\n\n",
                entry.arc_name, entry.node_name, entry.recap,
            ));
        }
    }

    if let Some(bible_context) = &request.bible_context {
        ai_bible_context_prompt::append_bible_context(&mut user, bible_context);
    }
    if let Some(affect_context) = &request.affect_context {
        ai_affect_context_prompt::append_affect_context(&mut user, affect_context);
    }

    // Surrounding scripts for continuity.
    if !request.surrounding_context.preceding_scripts.is_empty() {
        user.push_str("PRECEDING CONTENT (for continuity):\n");
        for script in &request.surrounding_context.preceding_scripts {
            user.push_str(script);
            user.push_str("\n---\n");
        }
        user.push('\n');
    }

    if !request.surrounding_context.following_scripts.is_empty() {
        user.push_str(
            "FOLLOWING CONTENT (for continuity — your output should lead naturally into this):\n",
        );
        for script in &request.surrounding_context.following_scripts {
            user.push_str(script);
            user.push_str("\n---\n");
        }
        user.push('\n');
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

    // RAG reference material.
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

    // Style notes.
    if let Some(notes) = &request.style_notes {
        user.push_str(&format!("STYLE NOTES: {notes}\n\n"));
    }

    if !anchors.is_empty() {
        crate::script_gap_output::append_answer_format(&mut user, anchors);
    } else if level == StoryLevel::Beat {
        user.push_str(
            "Write ONLY the screenplay text for this beat. \
             Do not include metadata, comments, or explanations.",
        );
    } else {
        user.push_str(&format!(
            "Write ONLY the structural outline for this {}. \
             Do not include metadata, comments, or explanations.",
            level_name
        ));
    }

    user
}

/// Build a chat prompt to generate a compact scene recap from a script.
pub(crate) fn build_recap_prompt(script: &str, preceding_recap: Option<&str>) -> ChatPrompt {
    let system = String::from(
        "You are a script continuity analyst. Given a screenplay scene, produce a \
         compact structured recap that captures the scene's end state. This recap \
         will be used as context for writing subsequent scenes to maintain continuity.\n\n\
         FORMAT (use this exact structure):\n\
         SCENE END STATE:\n\
         - Location: [INT/EXT. LOCATION - TIME]\n\
         - Characters present: [list]\n\
         - [Brief physical/emotional state of each character]\n\n\
         KEY ESTABLISHED FACTS:\n\
         - [Relationships, names, details that must remain consistent]\n\n\
         WHAT JUST HAPPENED:\n\
         - [3-5 bullet points summarizing key events in order]\n\n\
         RULES:\n\
         - Keep the total recap under 200 tokens.\n\
         - Focus on FACTS that downstream scenes must respect.\n\
         - Include character locations and physical states at scene end.\n\
         - Carry forward any still-relevant facts from the preceding recap.\n\
         - Do NOT include analysis or suggestions — only factual statements.\n\
         - Return ONLY the recap text, no commentary.",
    );

    let mut user = String::from("Generate a scene recap for this screenplay beat:\n\n");
    user.push_str("SCRIPT:\n");
    user.push_str(script);
    user.push('\n');

    if let Some(prev) = preceding_recap {
        user.push_str("\nPRECEDING SCENE RECAP (carry forward still-relevant facts):\n");
        user.push_str(prev);
        user.push('\n');
    }

    user.push_str(
        "\nProduce the scene recap now. Use the exact format specified. \
         Be concise — aim for 100-150 tokens.",
    );

    ChatPrompt { system, user }
}

/// Build a chat prompt for decomposing a parent node into children.
///
/// Works for any level: Act → Sequences, Sequence → Scenes, Scene → Beats.
pub(crate) fn build_decompose_prompt(request: &GenerateChildrenRequest) -> ChatPrompt {
    let parent_level = request.parent_node.level;
    let child_level = request.target_child_level;
    let child_label = child_level.label().to_lowercase();

    let mut system = format!(
        "You are a story structure analyst for a 30-minute TV episode. \
         Given a {} description, break it down into individual {}s.\n\n",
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
            system.push_str("EPISODE STRUCTURE:\n");
            system.push_str(
                "This is a TV episode. You MUST generate one act for each structural \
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
        } else {
            system.push_str(
                "EPISODE STRUCTURE:\n\
                 This is a standard 30-minute TV comedy (~22 min content). You MUST generate \
                 at least these acts:\n\
                 - Cold Open (~2 min) — hook the audience\n\
                 - Act One (~7 min) — establish the premise and central conflict\n\
                 - Act Two (~7 min) — complications and escalation\n\
                 - Act Three (~5 min) — climax and resolution\n\
                 - Tag (~30 sec) — final joke or button\n\n",
            );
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

    // Saved authored evidence takes precedence over unversioned recap continuity.
    if let Some(blocks) = &request.script_context {
        append_script_context(&mut user, blocks);
    }
    // Continuity.
    if !request.surrounding_context.preceding_recaps.is_empty() {
        user.push_str("CONTINUITY CONTEXT:\n");
        for entry in &request.surrounding_context.preceding_recaps {
            user.push_str(&format!(
                "- {} / {}: {}\n",
                entry.arc_name, entry.node_name, entry.recap,
            ));
        }
        user.push('\n');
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
