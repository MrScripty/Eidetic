# ui/src/lib/components/sidebar

## Purpose
This directory contains the right-hand control surfaces for arcs, change review, AI configuration, references, progression, and the nested story-bible panels.

## Contents
| File/Folder | Description |
|-------------|-------------|
| `AiConfigPanel.svelte` | Where the AI runs, how much of the story it reads at once, and whether it works out a scene's decisions first. It opens on the settings in use. |
| `ArcList.svelte` / `ArcDetail.svelte` | Story-arc browsing and editing. |
| `ChangeReviewPanel.svelte` / `changeReviewPanel.css` | Projection-backed change history review surface for accepted backend events and revision deltas. |
| `ReferencePanel.svelte` | Reference document management. |
| `ProgressionPanel.svelte` | Arc progression analysis display. |
| `bible/` | Story-bible and entity-detail panels. |

## Problem
The editor needs secondary control surfaces that expose story metadata and backend configuration without overloading the central beat editor.

## Constraints
- Sidebar panels share stores with the main editor shell.
- Large sidebar panels remain on the decomposition watchlist in `ADR-001`.

## Decision
Group all sidebar-facing panels here and track the larger configuration/detail panels for future focused splits instead of moving them across unrelated feature areas.

## Alternatives Rejected
- Folding sidebar behavior into `AppShell.svelte`: rejected because it would make the shell a dumping ground for unrelated panel logic.

## Invariants
- Sidebar panels remain downstream of shared store state and API actions.
- Story metadata editing and backend configuration stay distinct subareas.

- The Scenes tab comes from `../pages/SceneList.svelte` and is the default.

## Revisit Triggers
- A sidebar panel adds a second configuration workflow to `AiConfigPanel.svelte`.
- Sidebar tabs become numerous enough to justify another nesting layer.

## Dependencies
**Internal:** `ui/src/lib/stores`, `ui/src/lib/api.ts`, `ui/src/lib/components/sidebar/bible`.
**External:** Svelte.

## Related ADRs
- `ADR-001` decomposition baseline for oversized sidebar panels.

## Usage Examples
```svelte
<ReferencePanel />
```

## API Consumer Contract
- None identified as of 2026-03-08.
- Reason: sidebar components are internal UI consumers of server contracts.
- Revisit trigger: sidebar panels become separately packaged UI modules.

## Structured Producer Contract
- None identified as of 2026-03-08.
- Reason: sidebar panels edit existing schemas rather than defining them.
- Revisit trigger: sidebar flows begin emitting reusable saved panel configurations.
