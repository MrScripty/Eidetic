# ui/src/lib/components/review

## Purpose

What needs the writer's decision: disagreements in the story, scenes that may no longer fit, and what the AI decided in a scene.

## Contents

| File/Folder | Description |
|---|---|
| `ToCheckPanel.svelte` | The one list of everything open: questions first, then scenes that may no longer fit. |
| `QuestionCard.svelte` | One disagreement: both sides and where they come from, three answers, and the scenes it touches. |
| `questionText.ts` | What each side and each answer is called, and what the answer does. |
| `SceneFitNotice.svelte` | What changed since a scene was written, with "Write it again" and "It still fits". |
| `SceneDecisions.svelte` | What later scenes take from the selected scene, with change and remove. |
| `StatementEditor.svelte` | Put another value in a statement's place. |
| `TouchedScenes.svelte`, `SceneLink.svelte` | Links to scenes, named by their heading on the page. |
| `review.css` | Buttons, links, hints and errors shared by these and the page strips. |
| `review.ssr.test.ts` | Wording, both kinds of question, and the loading, empty, error and full states. |

## Problem

The AI follows what the story holds true. The writer has to see and correct that without learning how it is stored.

## Constraints

- Plain words. No numbers, handles or names of internal things on screen.
- Nothing here opens by itself or takes the keyboard from the page.

## Decision

One panel, in the place of the scene details, with a quiet count in the toolbar and the page footer. The scene details show the same notice for their own scene, from the same component and data.

## Alternatives Rejected

- A dialog for each question: it would interrupt typing.
- A separate notice for story changes beside the older "Needs review": two notices about one scene compete.
- Adding these to the sidebar's Review tab: that is the change history, which asks for nothing.

## Invariants

- The backend decides what disagrees, what an answer does and which scenes it touches. These components only word it.
- Every answer carries the version of each side that was on screen. A stale one changes nothing, and the panel says so and shows the current one.
- After an answer the keyboard goes to the next item, or to the panel's heading.

## Revisit Triggers

- Questions become so many that they need grouping or filtering.

## Dependencies

**Internal:** `$lib/stores/toCheck.svelte.ts`, `$lib/stores/sceneDecisions.svelte.ts`, `$lib/storyReviewApi.ts`.
**External:** Svelte.

## Related ADRs

- `ADR-003` writer text in generation. The design is in `docs/plans/agent-story-memory/plan.md`.

## Usage Examples

```svelte
<ToCheckPanel />
```
