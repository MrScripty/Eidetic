# crates/server/src/agent_loop

## Purpose
Runs a model with tools until it finishes, runs out of budget or is stopped.

## Contents
| File | Description |
|------|-------------|
| `mod.rs` | The loop, its limits and how each kind of failure is handled. |
| `conversation.rs` | The messages, written for native tool calls or plain JSON. |
| `reading.rs` | Finding tool calls in a reply, including ones the server missed. |
| `trace.rs` | What was sent, received and spent, saved in the project. |
| `service.rs` | An agent on one scene of the open project, starting from its brief. |
| `tests.rs` | Scripted model servers over real HTTP, and one whole scene task. |

## Problem
Small local models send empty or broken arguments, answer in prose and repeat
themselves. Some servers also fail to parse calls that the model wrote well. The
earlier harness ended the run at the first such mistake.

## Constraints
- A server can reuse its prompt cache only if earlier messages never change.
- llama.cpp refuses tools together with a response format, so finishing is a tool.
- Tool calls use blocking SQLite and must stay off the async threads.

## Decision
Each mistake goes back to the model as a tool result that says what to send. Four
mistakes in a row end the run. Native tool calls are used unless the server says
it has no support, or fails twice to read the model. The run then asks for one JSON
object per reply.

## Alternatives Rejected
- Reusing the old harness: it had one try per call and no way to return errors.
- Forcing a tool call with `tool_choice`: servers differ, and its effect on models
  that think first has not been measured.
- Streaming: part of a tool call cannot be run.

## Invariants
- Messages are only added. The one exception is the move to plain JSON, which
  happens at most once and rewrites the conversation.
- Every call gets a result, even when it is not run.
- The same successful call is not run twice unless stored data changed between.
- A run does not finish in a turn where another call failed.
- Stopping takes effect at once while waiting for the model. A tool call that has
  started is allowed to end, so a write is never half done.
- A trace that cannot be saved is reported and does not stop the run.

## Revisit Triggers
- Tests with real models show which recoveries help and which limits are wrong.
- The old llama.cpp parser faults are fixed in the versions Pumas serves.

## Dependencies
**Internal:** `ai_backends`, `story_memory`, `history_store`.
**External:** `tokio`, `serde_json`, `rusqlite`.

## Related ADRs
- `docs/plans/agent-story-memory/plan.md`

## Usage Examples
```rust
let (stop, cancel) = tokio::sync::watch::channel(false);
let result = run_scene_task(&state, task, cancel).await?;
```

## API Consumer Contract
- `run_scene_task` returns an outcome for every ending, including a spent budget.
  An error means the run could not start.
- `given` lists the facts the model was shown. Save it as the scene's receipt
  together with the scene's text.
- Send `true` on the channel to stop. Dropping the sender does not stop the run.
- The trace keeps prompts and replies, which hold the writer's text. Turns are
  kept for the latest 50 runs. API keys are never saved.
