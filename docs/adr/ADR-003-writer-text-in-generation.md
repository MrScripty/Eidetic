# ADR-003: The Writer's Text In Scene Generation

## Status

Accepted.

## Context

A writer writes parts of a scene and the AI writes the rest. Generation used to
replace one `.generated` block and place it before every block the writer had
added. The writer's lines reached the model only as background context, so a
draft could repeat or reword them. Editing a draft made its scene impossible to
generate again.

## Decision

The AI fills numbered gaps. Code assembles the scene.

- A target scene is read as **anchors** (the writer's passages) with a gap before,
  between and after them. The prompt shows the scene in order, and the model
  returns one text per gap. It is never asked to return an anchor.
- Assembly copies the writer's text from the saved blocks. It keeps block and span
  identities, provenance and locks. Text written by the AI is marked
  `AiGenerated`. Older AI drafts in the scene are replaced.
- Script spans decide ownership. `AiGenerated` and `System` text may be replaced.
  `UserEdited`, `Imported`, locked and unattributed text may not. Imported text is
  something the writer brought in, and no record says an AI wrote it. The writer
  can still edit or remove it.
- An anchor is widened to whole lines. A manual edit gives the writer the lines
  that changed, not the whole block. Accepting a reviewed AI replacement likewise
  leaves unchanged lines with their owner.
- The writer's characters are never normalised, including surrounding whitespace.
  Only the AI's text loses leading blank lines and trailing whitespace, in a gap,
  in a scene without anchors and in a proposed update. The page shows every saved
  line break, so breaks a model puts around its answer would look like the writer's.
- An answer is refused if a gap is missing, unclosed or out of order, if text lies
  outside the gaps, if a gap repeats an anchor, or if every gap is empty. The
  request is repeated once with the reason. A second refusal is reported and
  nothing is saved.
- The target receipt lists every block of the scene with its revision and locks. A
  change to any of them during generation refuses the late answer.

## Alternatives Rejected

- **The model returns the whole scene and code checks the anchors.** The writer's
  words would depend on the model copying them. A small copying error would either
  refuse a good draft or need approximate matching, which cannot promise exact text.
- **Keep one generated block and review every regeneration.** The writer's lines
  would still sit in the wrong place, and each new draft would need manual merging.

## Consequences

- Preservation does not depend on model quality. Whether a model follows the gap
  format does, and has not been measured.
- A scene can hold several AI blocks. Generation lineage still names one, the first
  written, so saved-edit fact checks and review proposals cover only that block.
- Drafts are still stored as `Action` text. Typed output needs a parser that keeps
  exact text and lineage that covers several blocks.
- Before each generation, code compares a few plain statements in the scene's notes
  and the writer's passages with known facts. A disagreement becomes a question for
  the writer. Everything less plain is left to the planning step or missed. See
  `story_memory/contradictions.rs`.
- The scene's facts are planned before the gaps are written and saved with them.
  A refused draft leaves no facts.

## Revisit Triggers

- Measured models often fail the gap format after one retry.
- Drafts need to be stored as typed screenplay blocks.
- The plain contradiction checks miss too much, or ask too often.
