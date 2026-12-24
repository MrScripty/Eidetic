# ADR-004: One Page Editor Over Saved Scenes

## Status

Accepted.

## Context

The screenplay was a list of boxes, one per saved block. A writer pressed Edit, typed
in a plain text box, chose a type from a list and pressed Save. Enter and Tab did
nothing useful, there was no page, and the PDF was the only way out. The review in
`docs/reports/ui-review-2026-12-24.md` ranks this as the largest gap with every
professional tool.

The backend already had the right guards: revisions, locks, provenance per span,
history and exact replay. A new editor had to keep them.

## Decision

**Editor.** The script is one ProseMirror document: scenes from the timeline, each
holding elements. ProseMirror gives a fixed schema, decorations that are not part of
the text, and transactions that can be refused. That is what locks, page breaks and
AI marks need.

| Option | Licence | Why not |
| --- | --- | --- |
| ProseMirror core | MIT | Chosen |
| TipTap | MIT | Wraps ProseMirror and adds an extension layer this editor would bypass |
| CodeMirror 6 | MIT | Line based. Elements, columns and page breaks would all be emulated |
| Lexical | MIT | Its maintained bindings are for React |

**Identity stays outside the document.** Each line has a key. Saved block IDs,
revisions, provenance and locks are looked up by that key.

**Scenes are saved whole.** `ReviseScene` carries every line of a scene and every
block revision it was based on. `StartScene` does the same for a scene that becomes
two, so no line is ever saved in neither. Both are one transaction, one history entry
and one replayable command. They replace four commands that each changed one block.

**One layout.** `eidetic_core::script::layout` counts lines and characters of 12 point
Courier. The page, the page count, the PDF and scene lengths all use it.

**Files.** Fountain and Final Draft are read and written from the same element list.
The PDF is drawn with `printpdf` from that layout. `genpdf`, which flows text its own
way, is gone.

## Consequences

- A stale page is refused as a whole and the writer chooses which version to keep.
- Words are undone in the editor. Creating and deleting clips is timeline history and
  is not part of that undo.
- Line attribution is computed when a scene is saved. `ADR-003` computes it when a
  scene is generated. The two should share one function.
- Dual dialogue, scene numbers, revision colours and title page details have no place
  in the element model yet. Import tells the writer what it left out.
- The native checks in `scripts/qualify-*.py` drive the page through
  `scripts/native_driver.py`. Their workflows pin the app source they were run
  against, so the pin has to move whenever the app changes.

## Revisit Triggers

- Two writers edit one script at once.
- Scripts are long enough that typing or layout becomes slow.
