# crates/server/src/scene_generation_tests

## Purpose
Whole stories generated through the public service against a synthetic model
server.

## Contents
| File | Description |
|------|-------------|
| `world.rs` | A saved project with scenes, beats, bible entries and lines, all made by commands. |
| `model.rs` | A server that answers planning and prose from two scripts and keeps every request. |
| `story.rs` | Facts passing from scene to scene, planning failures, questions and late answers. |
| `regenerating.rs` | Which facts a new draft retires, and which it keeps. |
| `writers_text.rs` | What a scene may start from, exact preservation, and contradictions found by code. |
| `filling.rs` | Writing every missing scene: order, chosen parts, skipped scenes, stopping and failures. |
| `after_an_edit.rs` | Which written scenes are offered for another look after an edit, and which are not. |
| `stopping.rs` | Closing a project during a run, and nodes left marked by a crash. |
| `prompt_size.rs` | A 120-scene project, with the prompt squeezed until it is refused, and the context size a server reports. |

## Problem
Planning, prompt, prose and saving are separate steps. Each can pass its own tests
while a fact is lost between them.

## Constraints
- No model runs, so nothing here measures writing quality.
- Sizes are characters. Token counts are estimates.

## Decision
Tests read the exact requests the server received and the saved project. The model
server follows a script, so a test decides what the model says and when.

## Alternatives Rejected
- Calling the runtime's inner functions: that would skip the steps between them.

## Invariants
- Every world has its own database file and server.

## Revisit Triggers
- Generation gains another model call.

## Dependencies
**Internal:** the generation, command and story memory services.
**External:** `tokio`, `serde_json`.

## Related ADRs
- `docs/adr/ADR-003-writer-text-in-generation.md`
- `docs/plans/agent-story-memory/plan.md`

## Usage Examples
```bash
KEEP_EXAMPLE=prompt.txt cargo test -p eidetic-server --lib what_scene_one_settles
```

## API Consumer Contract
- None. This directory is compiled only for tests.
