# crates/server/src/story_memory

## Purpose
What the story has settled, resolved for any scene. The app, the agent loop and
the MCP server all read and write it through this module.

## Contents
| File | Description |
|------|-------------|
| `schema.rs` | Tables, triggers and the one-time update of older projects. |
| `order.rs` | Scenes with their lasting numbers, in the order they happen. |
| `names.rs` | Finding bible entries by name, alias, part of a name or near spelling. |
| `facts.rs` | The rule for what is true as a scene begins, and what comes later. |
| `record.rs` | Recording, revising, retiring and answering facts. |
| `plan.rs` | What a generated scene does to facts, saved with its text or rehearsed and undone. |
| `contradictions.rs` | Questions about the writer's own words, found without a model. |
| `scenes.rs` | Placing scenes in the story, and the facts each was written from. |
| `read.rs` | Finding scenes, bible entries and facts, and `look_up`. |
| `script.rs` | `read_scene` and `find_in_script`. |
| `affected.rs` | `scenes_affected`. |
| `impact.rs` | Written scenes that no longer fit what the story holds true, and why. |
| `review.rs` | Questions, what a scene decided, and the writer's corrections, in plain words. |
| `brief.rs` | `scene_brief` within a fixed size, and the same facts in sections for a scene's prompt. |
| `render.rs` | Facts as short plain lines. |
| `tools.rs` | The tools a model sees, with lenient arguments and errors it can act on. |
| `service.rs` | The same operations for the open project in the app. |
| `mcp.rs` | The same tools for outside agents, over MCP. The program is `crates/server/mcp/main.rs`. |
| `tests/` | Rules, writes, briefs, tools, migration and a 500-scene story. |

## Problem
A writer changes a story out of order, and an agent writing one scene must know
what is true there. Time in milliseconds, whole-graph reads and database ids each
made small models give wrong answers or stop.

## Constraints
- A fact from a later scene must never read as current.
- An AI write must never override the writer.
- Scenes move, and every save re-inserts all of them.
- Replies must fit a small model's context.

## Decision
Facts start in a scene. SQLite picks one fact for each address, which is the set
of facts that replace each other, such as one person's location. A writer's
active fact wins, then the latest start. Models use handles such as `S12` and
`F31`.

Where a fact starts and where the script says it are separate. A brother first
mentioned in the last scene was always a brother. Facts that start later are
listed under their own heading, so a scene neither contradicts nor reveals them.

An AI fact counts at once, marked as the AI's. One that disagrees with an active
writer's fact is kept as a question and is not used until the writer accepts it.

A generated scene lists what it will settle first. `plan::rehearse` runs the real
save in a transaction and rolls it back, so the model is told exactly what saving
would do, and later calls of that run see the plan. `plan::save_in_transaction`
then saves facts, statements and the receipt in the change that saves the text.

`story_fact_statements` lists which scenes and beats state each AI fact. Writing
one of them again retires a fact only if no other states it. If another does, the
fact moves to the first scene that still says it.

A question about the writer's own words closes itself when the words change so that
they agree again. Turning down the AI's version does not hide a later line of the
writer's that says the same thing.

`impact.rs` measures a written scene from the change that saved it. It compares the
facts the scene was given, and the facts its text states, with what holds now. A
value that was changed back is no longer a cause.

## Alternatives Rejected
- Saving planned facts at once and removing them if the scene fails: a crash
  between the two would leave them true.
- Retiring everything the old draft said when there is no new plan: a planning
  failure would then lose facts that still hold.
- Walking the graph with tools: models lose their place and mix up times.
- Joining scene order to each fact: SQLite scanned all scenes for every fact, and
  a brief took over half a second at 500 scenes in a debug build.
- Keeping "is current" on each row: moving one scene would rewrite many rows.

## Invariants
- `facts::current` is the only rule for what is true. `facts::winner` repeats it
  for facts already loaded, and a test compares the two on random stories.
- A winner that has stopped is not replaced by an older fact.
- A deleted scene takes its facts out of every answer. Restoring the scene brings
  them back, with the same number.
- An AI fact goes with the scene that says it. A writer's fact stays.
- No reply or refusal holds a database id.
- Every write uses the command history, is saved once, and checks for changes
  made since the caller's read.
- An AI fact the writer accepts or restates is the writer's, and no new draft
  retires it.
- A question that is open, or that the writer turned down, is not asked again.
- No text for the writer names a handle, a kind or a table.
- Receipts hold the facts a scene was given. What it set is found from the facts.

## Revisit Triggers
- A project has several timelines that never meet.
- The one-holder rule for objects gets in a writer's way.
- Token estimates, which divide characters by four, prove too rough.

## Dependencies
**Internal:** `history_store`, the bible, script, timeline and context stores, and
`eidetic_core::contracts` and `eidetic_core::story::scene_order`.
**External:** `rusqlite` with its bundled SQLite, which includes FTS5.

## Related ADRs
- `docs/plans/agent-story-memory/plan.md` holds the design and its open
  questions.

## Usage Examples
```rust
let mut tools = StoryTools::open(&project, StoryTool::PLANNERS, run_id)?;
let reply = tools.call("look_up", &json!({"about": ["Mara"], "scene": "S12"}));
```

```bash
cargo run -p eidetic-server --bin eidetic-story-mcp -- "My Story.db"
```

## API Consumer Contract
- `service` functions act on the open project and announce changes with
  `BibleChanged`. The desktop commands are in `src-tauri/src/commands/story_memory.rs`
  and `src-tauri/src/projections/story_memory.rs`.
- An answer or correction carries the version of each side that was shown. If either
  has changed, it is refused as a conflict and nothing is saved.
- `StoryTools` opens the file itself. Without a writing tool it opens read-only.
- The MCP server is safe beside the open app, because SQLite gives each read one
  snapshot. It only reads unless given `--allow-writes`. The app gets no notice
  of outside writes, so its view stays old until it reads the facts again.
- MCP support is written by hand: five methods did not justify a dependency.
