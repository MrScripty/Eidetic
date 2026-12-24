//! The prompt and answer format for writing around the writer's passages.
//!
//! The model is shown the scene with numbered gaps and returns only the gaps.
//! It is never asked to copy the writer's text, so a copying slip cannot reach
//! the screenplay.
use eidetic_core::contracts::{ScriptAnchor, ScriptBlockKind};

use crate::prompt_format::ChatPrompt;

/// Why an answer cannot be saved. Shown to the writer and, once, to the model.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum GapRejection {
    #[error("gap {0} is missing, unfinished or out of order")]
    MissingGap(usize),
    #[error("line {0} is outside the numbered gaps")]
    OutsideGaps(usize),
    #[error("line {0} has a gap or anchor label where story text belongs")]
    StrayLabel(usize),
    #[error("gap {gap} repeats your passage {anchor}")]
    RepeatsAnchor { gap: usize, anchor: usize },
    #[error("every gap was empty")]
    NoNewText,
}

/// Show the whole scene in order: the writer's passages and the gaps.
pub(crate) fn append_scene_with_gaps(user: &mut String, anchors: &[ScriptAnchor]) {
    let total = anchors.len();
    user.push_str(
        "USER-WRITTEN ANCHORS (already in the script; you write only the gaps around them):\n\
         This is the scene in script order. The writer's passages are final. Do not repeat, \
         reword, correct or continue them inside a gap, and do not contradict them.\n\n",
    );
    for (index, anchor) in anchors.iter().enumerate() {
        let number = index + 1;
        user.push_str(&format!(
            "[GAP {number}]\n\
             [ANCHOR {number} of {total} | between gap {number} and gap {} | block_type={}]\n\
             {}\n[/ANCHOR {number}]\n",
            number + 1,
            crate::script_store_codec::encode_block_kind(&anchor.block_kind),
            anchor.text,
        ));
    }
    user.push_str(&format!("[GAP {}]\n\n", total + 1));
}

pub(crate) fn append_answer_format(user: &mut String, anchors: &[ScriptAnchor]) {
    let gaps = anchors.len() + 1;
    user.push_str(&format!(
        "Write the missing text for gaps 1 to {gaps}. Read in order with the writer's passages, \
         the gaps must make one continuous scene. Answer with every gap, in order, in exactly \
         this form, and nothing else:\n",
    ));
    for gap in 1..=gaps {
        user.push_str(&format!("[GAP {gap}]\nnew text\n[/GAP {gap}]\n"));
    }
    user.push_str(
        "Leave a gap empty (its two label lines with nothing between them) when nothing is \
         missing there. Do not include the writer's passages, metadata, comments or explanations.",
    );
}

/// The same request again, with the reason the first answer was unusable.
pub(crate) fn retry_prompt(prompt: &ChatPrompt, rejection: &GapRejection) -> ChatPrompt {
    ChatPrompt {
        system: prompt.system.clone(),
        user: format!(
            "{}\n\nYour previous answer could not be used: {rejection}. \
             Answer again in the exact form above.",
            prompt.user
        ),
    }
}

enum Label {
    Open(usize),
    Close(usize),
    Other,
}

fn label(line: &str) -> Option<Label> {
    let line = line.trim();
    let inner = line.strip_prefix('[')?;
    let (closing, inner) = match inner.strip_prefix('/') {
        Some(inner) => (true, inner),
        None => (false, inner),
    };
    let number = |rest: &str| rest.strip_suffix(']')?.trim().parse::<usize>().ok();
    if let Some(rest) = inner.strip_prefix("GAP ") {
        return Some(match (number(rest), closing) {
            (Some(gap), false) => Label::Open(gap),
            (Some(gap), true) => Label::Close(gap),
            (None, _) => Label::Other,
        });
    }
    inner.starts_with("ANCHOR ").then_some(Label::Other)
}

/// Read one text per gap. Anything ambiguous is refused, never repaired: a
/// truncated answer has no closing label, and stray prose may be story text.
pub(crate) fn parse_gaps(
    output: &str,
    anchors: &[ScriptAnchor],
) -> Result<Vec<String>, GapRejection> {
    let expected = anchors.len() + 1;
    let mut gaps: Vec<String> = Vec::with_capacity(expected);
    let mut open: Option<String> = None;
    for (index, line) in output.split_inclusive('\n').enumerate() {
        let current = gaps.len() + 1;
        match (label(line), &mut open) {
            (Some(Label::Open(gap)), None) if gap == current && gap <= expected => {
                open = Some(String::new());
            }
            (Some(Label::Close(gap)), Some(_)) if gap == current => {
                gaps.extend(open.take());
            }
            (Some(Label::Open(_)), None) => return Err(GapRejection::MissingGap(current)),
            (Some(_), _) => return Err(GapRejection::StrayLabel(index + 1)),
            (None, Some(text)) => text.push_str(line),
            // Models often wrap a whole answer in a code fence.
            (None, None) if line.trim().is_empty() || line.trim().starts_with("```") => {}
            (None, None) => return Err(GapRejection::OutsideGaps(index + 1)),
        }
    }
    if gaps.len() < expected {
        return Err(GapRejection::MissingGap(gaps.len() + 1));
    }
    if gaps.iter().all(|gap| gap.trim().is_empty()) {
        return Err(GapRejection::NoNewText);
    }
    refuse_repeated_anchors(&gaps, anchors)?;
    Ok(gaps)
}

/// The assembled scene must hold each passage once. Character cues, scene
/// headings and similar labels recur in any script, so those only count as a
/// repeat right beside the passage itself.
fn refuse_repeated_anchors(gaps: &[String], anchors: &[ScriptAnchor]) -> Result<(), GapRejection> {
    let gaps: Vec<Vec<&str>> = gaps.iter().map(|gap| content_lines(gap)).collect();
    for (index, anchor) in anchors.iter().enumerate() {
        let passage = content_lines(&anchor.text);
        if passage.is_empty() {
            continue;
        }
        let repeated = if recurs_normally(anchor, &passage) {
            [
                (index, gaps[index].ends_with(&passage)),
                (index + 1, gaps[index + 1].starts_with(&passage)),
            ]
            .into_iter()
            .find_map(|(gap, repeats)| repeats.then_some(gap))
        } else {
            gaps.iter()
                .position(|gap| gap.windows(passage.len()).any(|lines| lines == passage))
        };
        if let Some(gap) = repeated {
            return Err(GapRejection::RepeatsAnchor {
                gap: gap + 1,
                anchor: index + 1,
            });
        }
    }
    Ok(())
}

fn content_lines(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect()
}

fn recurs_normally(anchor: &ScriptAnchor, passage: &[&str]) -> bool {
    passage.len() == 1
        && (matches!(
            anchor.block_kind,
            ScriptBlockKind::SceneHeading
                | ScriptBlockKind::Character
                | ScriptBlockKind::Parenthetical
                | ScriptBlockKind::Transition
        ) || !passage[0].chars().any(char::is_lowercase))
}

/// Live preview of an answer that is still arriving: labels are hidden and each
/// passage appears after the gap before it closes. A preview is never saved.
pub(crate) struct GapPreview<'a> {
    anchors: &'a [ScriptAnchor],
    line: String,
}

impl<'a> GapPreview<'a> {
    pub(crate) fn new(anchors: &'a [ScriptAnchor]) -> Self {
        Self {
            anchors,
            line: String::new(),
        }
    }

    pub(crate) fn push(&mut self, token: &str) -> String {
        if self.anchors.is_empty() {
            return token.to_owned();
        }
        self.line.push_str(token);
        let mut shown = String::new();
        while let Some(newline) = self.line.find('\n') {
            let line: String = self.line.drain(..=newline).collect();
            match label(&line) {
                Some(Label::Close(gap)) => {
                    if let Some(anchor) = gap.checked_sub(1).and_then(|gap| self.anchors.get(gap)) {
                        shown.push_str(&anchor.text);
                        if !anchor.text.ends_with('\n') {
                            shown.push('\n');
                        }
                    }
                }
                Some(_) => {}
                None => shown.push_str(&line),
            }
        }
        shown
    }
}

#[cfg(test)]
#[path = "script_gap_output_tests.rs"]
mod tests;
