# crates/server/src/story_memory/tests

## Purpose
Tests of story memory against real SQLite files.

## Contents
| File | Description |
|------|-------------|
| `mod.rs` | A small story to build on: scenes, bible entries, script and facts. |
| `reads.rs` | What is true where: flashbacks, moves, ties, deletions, beliefs and cycles. |
| `writes.rs` | Writer precedence, questions, replay, stale writes and affected scenes. |
| `brief.rs` | Brief contents, labels and size. |
| `tools.rs` | Tool replies, lenient arguments and what each error tells the model. |
| `service.rs` | The app's own calls, and what waits for the writer. |
| `mcp.rs` | Conversations with clients of both protocol forms. |
| `contradictions.rs` | Which plain statements become questions, and which are left alone. |
| `migration.rs` | Projects from before story memory. |
| `scale.rs` | 500 scenes and 5,000 facts, and the query plans behind them. |

## Problem
Wrong answers about time look plausible, so they need a test for each way a
scene can move.

## Constraints
- Tests need no model and no network.
- Timing depends on the machine, so only sizes and query plans are asserted.

## Decision
Fixtures insert timeline, bible and script rows directly. Facts go through the
real commands. One test generates random stories and compares the SQL rule with
the plain Rust one.

## Alternatives Rejected
- Building fixtures through every command: slow at 500 scenes, and it tests
  other modules.

## Invariants
- A new way for a scene to move or vanish gets a test here.

## Revisit Triggers
- The timeline, bible or script tables change.

## Dependencies
**Internal:** the parent module and its stores.
**External:** `rusqlite` and `serde_json`.

## Related ADRs
- `docs/plans/agent-story-memory/plan.md`

## Usage Examples
```bash
cargo test -p eidetic-server --lib story_memory::tests::scale -- --nocapture
```
