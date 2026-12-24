# crates/core/src/script

## Purpose
This directory contains screenplay-format helpers used to interpret generated text, estimate page/runtime shape, and merge user/AI edits safely.

## Contents
| File/Folder | Description |
|-------------|-------------|
| `layout.rs` | Industry page layout: columns, wrapping, page breaks, (MORE) and (CONT'D), scene lengths. |
| `fountain.rs` | Reads and writes Fountain, and reads AI drafts, which arrive as plain screenplay text. |
| `fdx.rs` | Reads and writes Final Draft XML. |
| `layout_tests.rs`, `fountain_tests.rs` | Page rules and round trips. |
| `merge.rs` | Merge helpers for edit reconciliation. |
| `mod.rs` | Script module exports. |

## Problem
AI-assisted writing and export features need screenplay-aware utilities instead of treating scripts as opaque text blobs.

## Constraints
- Formatting heuristics must stay fast enough for local editing loops.
- Merge behavior must preserve user edits when AI content changes.

## Decision
One element list describes a screenplay. The page on screen, the PDF, both file formats and the page count all come from it, so they cannot disagree. Pages are counted in lines and characters of 12 point Courier, as the industry does.

## Alternatives Rejected
- Treating scripts as plain text only: rejected because screenplay-aware structure matters for editing and export.

## Invariants
- The layout decides page breaks. The interface and the PDF only draw them.
- Export then import keeps every element's kind and words. Fountain syntax that would
  be misread is forced with its marker.
- Files are untrusted. FDX is parsed without DTDs or external entities, and sizes are
  limited by the server before parsing.
- Script helpers remain independent from transport and persistence layers.
- Merge utilities preserve ordering and user-authored content boundaries as much as possible.

## Revisit Triggers
- Dual dialogue, scene numbers or revision marks need a place in the element model.

## Dependencies
**Internal:** `crates/core/src/timeline`.
**External:** Uses only shared crate dependencies already owned by `eidetic-core`.

## Related ADRs
- `ADR-001` decomposition baseline for oversized modules.
- `ADR-004` page editor.

## Usage Examples
```rust
use eidetic_core::script::{fountain, layout};

let imported = fountain::read(text);
let pages = layout::layout(&imported.elements).page_count;
```

## API Consumer Contract
- None identified as of 2026-03-08.
- Reason: consumers are internal modules and tests.
- Revisit trigger: script helpers become a published standalone package or binding.

## Structured Producer Contract
- Screenplay element classifications and merge semantics are consumed by export and editor layers.
- Changes to element labeling or merge ordering require synchronized downstream updates.
