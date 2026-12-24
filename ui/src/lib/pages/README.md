# ui/src/lib/pages

## Purpose
The screenplay as one document on pages: what each key does, how text is saved, and what is marked on the page.

## Contents
| File/Folder | Description |
|-------------|-------------|
| `schema.ts` | The document: scenes from the timeline, each holding elements. |
| `elements.ts` | Element names, and what Enter and Tab start after each. |
| `commands.ts` | Editing commands that never join or remove a scene. |
| `passages.ts` | A saved passage as the lines on the page, with every line break kept. |
| `sceneSaves.ts` | The queue of unsaved scenes: revisions, retries, refusals, conflicts, locks and new scenes. |
| `pageSession.svelte.ts` | The open script. It owns the document, undo history and saves, and publishes `pages` for the interface. |
| `scriptScenes.ts` | Which clips hold screenplay, in what order, and whose words they hold. |
| `decorations.ts` | Page breaks, continued speeches, AI text, locks, streaming text and find matches. |
| `find.ts`, `suggestions.ts` | Find and replace, and completion of names, places and times. |
| `*.test.ts` | Keys, scene boundaries, save outcomes, ordering, find and suggestions. |

## Problem
Screenwriters write in one continuous document. Eidetic stores a scene per timeline clip and must know who wrote each line, what is locked, and whether text changed elsewhere.

## Constraints
- The backend owns saved text, identity, provenance and history.
- An AI passage is one saved block that reads as several elements.
- A saved line may hold line breaks that its element would not have.
- A save can fail, be refused, or finish without its answer arriving.

## Decision
Edit one ProseMirror document. Hold saved identity beside it, by line key, never in it. Save whole scenes in order. See `ADR-004`.

## Alternatives Rejected
- One text box per block: it was the previous editor, and no writer could type through it.
- Saving each keystroke or block: undo, paste and scene changes touch many blocks at once.

## Invariants
- Text leaves the queue only when the backend confirms it, or when the writer chooses the saved version.
- A save of unknown result is repeated unchanged, with the same command ID, before any other save of that scene.
- Text that changed elsewhere never replaces unsaved text. The writer chooses.
- Scenes belong to the timeline. Deleting, joining and pasting text cannot remove one.
- A new scene stays on screen until its clip has reached the timeline, and it is saved in one command with the text that moved out of its source.
- Saved text comes back exactly as it was typed, line breaks included. A line break is not accepted on a line without words, because it could not be kept.
- Locked text cannot be edited, replaced or moved into another scene.
- Page breaks come from the backend layout. This module only places them.
- Undo covers words. A clip that was created stays on the timeline.

## Revisit Triggers
- Two people edit one script at once.
- Dual dialogue, scene numbers or revision colours are added to the element model.

## Dependencies
**Internal:** `$lib/api.js`, `$lib/stores/*`, `$lib/scriptTypes.js`.
**External:** `prosemirror-*` core packages.

## Related ADRs
- `ADR-004` page editor.

## Usage Examples
```ts
syncPages();
const unmount = mountPages(element);
if (!(await savePages())) showUnsavedWarning();
```
