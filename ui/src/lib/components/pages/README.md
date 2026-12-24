# ui/src/lib/components/pages

## Purpose
The interface around the screenplay document: the sheet, find bar, footer, scene list and save problems.

## Contents
| File/Folder | Description |
|-------------|-------------|
| `ScriptPages.svelte` | The desk and sheet, its fit to the panel, and the suggestion list. |
| `pages.css` | Element columns and marks, in the same character widths as the core layout. |
| `PagesFooter.svelte` | Element choice, undo, next unwritten scene, page count and save state. |
| `FindBar.svelte` | Find and replace. |
| `SceneList.svelte` | Every scene with its page, whose words it holds and anything to check. |
| `JustWritten.svelte` | Once after a scene is written: what the AI decided that later scenes follow, or that it wrote without working that out. |
| `FillDialog.svelte` | Choose which missing scenes to write, and see what became of each. |
| `FillStatus.svelte` | Progress of that run under the page, with Stop, and its result. |
| `fillText.ts` | The wording of a run, its scenes and its button. Tested with `stores/fillRun`. |
| `SceneProblems.svelte` | Text that was refused, changed elsewhere or lost its clip, with the writer's choices. |

## Problem
The page has to look like the printed page and stay readable beside other panels.

## Constraints
- A line must end on screen where it ends on paper.
- AI text must be recognisable without colour alone.

## Decision
Measure one character of the page font and lay out in that unit. Narrow the outer margins before the text column. Mark AI text in blue with a bar in the margin.

## Alternatives Rejected
- The CSS `ch` unit: WebKitGTK can keep the width of a fallback font.
- Scaling the sheet: text becomes too small to write in.

## Invariants
- These components read `pages` and call `pageActions`. They hold no screenplay text.
- Choosing a clip on the timeline scrolls to its scene without taking the keyboard.
- What the AI did is told in strips under the page. They never take the keyboard.
- Page break, speaker and placeholder text is never part of the script.

## Revisit Triggers
- The page needs its own zoom or a dark sheet.

## Dependencies
**Internal:** `$lib/pages/*`, `$lib/stores/*`.
**External:** `@fontsource/courier-prime`.

## Related ADRs
- `ADR-004` page editor.

## Usage Examples
```svelte
<ScriptPages />
```
