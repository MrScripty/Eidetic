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
| `SceneList.svelte` | Every scene with its page and whose words it holds. |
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
