# Agent Story Memory Plan

Status: 2026-12-24. Steps 1 to 5 of the order of work are built. So is step 6, except
story order, which waits for a decision on how flashbacks and dreams are marked. No
model has been run, so nothing here says how well one uses the tools or writes.

## Goal

The writer supplies parts of a story: some lines, some notes, some facts. The AI
writes what is missing and keeps up with later edits. A local model of roughly
8B to 35B must be able to read and update story memory reliably while doing so.

## What we know

From the code audit at `45da7ec7`:

- No agent runs in the product. The workflow harness and its 12 tools are
  reachable only from tests, and graph proposals cannot be accepted.
- The first malformed or rejected tool call ends the run. The model never sees
  the error, the argument shapes, or the id of the scene it is working on.
- Timed facts are raw millisecond values unrelated to scenes. Generation passes
  no story time, so adding one timed value to a field hides that field.
- Injuries, possessions, whereabouts and knowledge have nowhere to go, and
  changing a timed fact flags no scene.
- Generation gets the first 200 bible nodes in sort order, whatever the scene.

From `story-memory-bench`:

- State by story time, with checks in code and narrow questions for models, beat
  vector search, an untimed graph and Eidetic's current design.
- An untimed graph leaked superseded facts and raised about 7 false alarms per
  edit.
- Tuning that system further has stopped paying. Much of its loss is in
  recovering facts from finished prose.

From outside research (details and caveats in the research notes below):

- The best-controlled study found that adding graph tools to embedding search
  clearly helped one of nine open models. It tested code, not fiction.
- Reported failures with graphs are wrong relations, loops, early stops and ids
  in the wrong form.
- Few tools, few rows and a separate reader for large results held up well at 9B
  and 27B in one author-run study.

## Options considered

| Option | Problem | Decision |
|---|---|---|
| Fix the 12 graph tools | The model still has to find ids, walk edges and work out what is true when | Replace |
| Port `state-keyframes` whole | 4,379 lines, in memory, over 100 settings, three model roles | Port the idea and the small pure core only |
| Search over plain text only | Cannot say what is true at a point in the story, or who knows it | Keep as one tool beside facts |
| Whole script in the prompt | Superseded facts stay visible; cost grows with every scene | Keep as a benchmark arm; it must be beaten |
| Agent edits files or writes code over the graph | Needs strong coding ability and a sandbox | Not now |
| Story facts in SQLite, resolved by code, behind a few task-level tools | Extraction from the writer's own text is still imperfect | **Chosen** |

## Rules

1. **The model never walks the graph.** Code resolves names, time and
   relationships. The model asks about people, things and scenes by name.
2. **Every read says when.** Reads take a scene, and return what is true as that
   scene begins. Later facts are never returned as current. They appear apart,
   under "Settled later", so a scene neither contradicts nor reveals them.
3. **The brief comes first.** Code assembles what a scene needs and puts it in
   the prompt. Tools are for follow-up questions, so a model that never calls a
   tool still does acceptable work.
4. **Facts are saved when a scene is written,** not recovered from prose
   afterwards. Extraction is only for text the writer wrote or imported.
5. **The writer outranks the AI.** An AI fact cannot replace a writer's fact.
   Writer facts that disagree become a question for the writer.
   What the AI invents still counts: other scenes see it at once, marked as the
   AI's, until the writer replaces it.
6. **Mistakes are recoverable.** Every tool error says what was wrong and what to
   send instead, and goes back to the model.

## Data

### Story order

Facts belong to scenes, not to milliseconds, so moving a scene moves its facts.

- A scene's place in the story defaults to its place on screen.
- The writer can say that a scene happens before or after another scene, or
  before the story starts. Code derives one order from that and refuses cycles.
- The interface must show that the default is an assumption.

This changes an earlier rule that screen position never stands in for fictional
time. That rule left every scene without a story time, so timed facts could not
be used in generation at all.

### Facts

One table, `story_facts`, written through the existing command, event and
revision history.

| Column | Meaning |
|---|---|
| `subject_node_id` | Bible node the fact is about |
| `kind` | One of the kinds below |
| `object_node_id` or `value_text` | What it says |
| `negated` | "Does not have", "does not know" |
| `holder_node_id`, `stance` | Null for what is true; otherwise who `believes`, `claims` or `intends` it |
| `from_scene`, `from_order` | Where it starts; null means true from the start |
| `until_scene` | Where it stops, when that is stated |
| `stated_scene` | Where the script says it, which can be later than where it starts |
| `source` | `writer`, `ai` or `imported` |
| `evidence` | Script blocks or bible field that support it |
| `status` | `current`, `question` or `retired` |

Starting kinds: `location`, `holds`, `life`, `health`, `restraint`, `condition`,
`appearance`, `knows`, `relationship`, `goal`, `trait`, `event`.

- `location`, `life`, `health`, `restraint`, `condition` and `appearance` hold one
  value per subject: a later one replaces the earlier.
- An object has one holder at a time.
- `event` records something that happened once and is never "current state".
- Passing moods and postures are not facts. The AI's are refused; the writer may
  record what they like.

Where a fact starts and where it is stated are different. A line in scene 30 can
show that two people were always brothers. That fact is current from scene 1.

Scene columns hold the scene's lasting number, which is also its handle, so a
move or a save never breaks a fact. A deleted scene takes its facts out of every
answer. An AI fact goes with the scene that states it; a writer's fact does not.

Existing baseline fields and timed snapshots stay where they are and are read
through the same resolver. An unknown story time must return the baseline and say
so, never hide it.

### Receipts

Each written scene records the facts it was given. The facts it set are those
that start in it, so they are not stored twice. When a fact changes, the scenes to look at are those where the value *entering the scene*
differs before and after, stopping where the two agree again. For scenes the
writer wrote, the link is the people and things they name.

## Tools

One backend service, `StoryMemory`, serves the interface, prompt assembly, the
agent loop and any outside agent. The tools are thin wrappers over it.

| Tool | Arguments | Returns |
|---|---|---|
| `scene_brief` | `scene` | Where and when, who is present and their state, what they know or wrongly believe, open threads, the writer's lines, the scenes either side |
| `look_up` | `about` (1-3 names), `scene`, optional `kind` | Current facts, each with its handle and since when; up to 12, then a count |
| `find_in_script` | `words`, `scene`, optional `include_later` | Up to 5 passages with scene and line |
| `read_scene` | `scene`, optional `from_line` | The text of one scene, in parts when it is long |
| `record_facts` | `scene`, `facts` (1-10), each with an optional `since` | Per fact: saved, already known, a question for the writer, or refused with the reason |
| `scenes_affected` | `fact` | Scenes where the change matters, with old and new value |

Each workflow gets only the tools it needs. A writer gets the four reads; a
planner also gets `record_facts`. Finishing is a tool too, because llama.cpp
rejects requests that combine tools with a response schema.

Interface details that matter for small models:

- Scenes are `S12` and facts are `F31`. A handle returned by one tool is accepted
  as is by the next. Database ids never appear.
- Names match on aliases, case and close spelling. If two match, the error lists
  both.
- Argument schemas are flat, closed and enumerated where possible, with
  properties in alphabetical order (a known Gemma 4 parser bug drops others).
- Results are short plain lines, not nested JSON, with a hard token limit and an
  explicit "and 9 more" when cut.
- A fact line reads: `F31 Mara holds the brass key (since S4, writer)`.
- The backend creates command ids and records run, turn and call for each write.

## Agent loop

- Use native tool calls on the existing OpenAI-compatible route, with a parsed
  JSON fallback for servers that have none. Pumas v0.9.0 reports per serving
  whether `tool_calls` and `reasoning` are supported; check, do not guess.
- History is append-only so the server can reuse its prompt cache.
- Errors return to the model as tool results. An identical repeated call returns
  a short notice, not the same data. Limit consecutive errors, total calls, tokens
  and wall-clock time, and support cancelling.
- When the budget ends, the scene is still written from the brief.
- A server that cannot parse what the model wrote twice in a row is asked for
  plain JSON from then on. This rewrites the history once.
- The trace keeps the prompt, raw output, model identity, tokens and timing.

## Writing a scene

1. Code builds the brief. The model may ask follow-up questions.
2. The model lists the facts the scene will set. Code checks them against memory
   and against the writer's facts before any prose is written.
3. The model writes around the writer's lines.
4. Code checks the lines are intact. A model checks the prose against the brief
   and the planned facts.
5. Text, facts and receipt are saved together in one change.

## Order of work

1. Facts table, story order, resolver, and the fix for hidden baselines.
2. `StoryMemory` service, brief and tools, with tests at 500 scenes and 5,000
   facts.
3. Agent loop with native tool calls and recoverable errors. Remove the 12 old
   tools and the proposals that cannot be accepted, once nothing uses them.
4. Generation uses the brief instead of the first 200 nodes. This waits for the
   writer-lines work on `feat/user-line-anchors`.
5. A standard-input server exposing the same tools over MCP, so the benchmark and
   outside agents use the real implementation.
6. Interface: a scene's facts, the questions waiting for the writer, and story
   order.

## Built, and where it differs

- **Step 1.** `story_facts`, story order and one rule for what is true. The hidden
  baseline is fixed in generation.
- **Step 2.** `story_memory` in `eidetic-server`: brief, tools and app services.
- **Step 3.** `agent_loop`. The 12 old tools, their harness and the graph proposals
  are gone. Their tables and history still open.
- **Step 4.** Scenes and beats are written from the brief, and save what they
  settle with their text. Outlines still use the first 200 bible nodes.
- **Step 5.** The `eidetic-story-mcp` program. It only reads unless started with
  `--allow-writes`.
- **Step 6, without story order.** The writer answers questions, corrects what a scene
  decided, has every missing scene written, and sees which scenes may no longer fit.
  Screenshots and what was not checked are in
  [the fill-in report](../../reports/fill-in-2026-12-24.md).

Changes from the design above, and why:

- Facts use scene numbers and not node ids. The number is the handle a model
  sees, and the project save deletes and re-inserts every node.
- `scene_brief` and `look_up` list later facts under their own heading. The first
  design left them out, so a scene could contradict one without any warning.
- The AI may move on from a writer's `location`, `holds` or `restraint` in a later
  scene, because people move and things change hands. Asking each time would stop
  it filling in a story. In the writer's own scene, for a fact the writer gave an
  end, and for every other kind, a different AI value becomes a question. `health`
  and `appearance` stay strict because each holds one value: "has a fever" would
  otherwise replace "lost her left hand".
- An AI fact is refused if the same fact changed since the agent last read it.
- Text search uses SQLite's FTS5, which is already in the build.
- MCP is written by hand, about 160 lines. The protocol dropped its handshake in
  2026-07-28, and older clients still use it, so both are answered.
- Traces are kept in full for the latest 50 runs.
- There is one notice for a scene that may no longer fit. Story facts and the older
  screenplay, note and bible causes share it. Only what the writer changed counts, so
  the AI filling a scene does not put its neighbours in doubt. What that scene
  settles still can.
- A run over many scenes writes scenes in story order. It leaves a scene that holds
  only the writer's lines alone unless they ask, because it may be finished.
- A local model's context size is read from its server. The writer sets a size only
  when the server does not give one.

## How a scene is written

1. Code asks the writer about plain contradictions between the scene's notes or
   lines and known facts.
2. Code reads the brief, the bible entries involved, the script around the scene
   and the writer's lines in one snapshot.
3. The model lists what the scene settles. It has the four read tools and
   `record_facts`, up to 6 turns, 8 calls and 4 minutes.
4. The model writes the prose. The prompt says what to make true and what is not
   decided.
5. Text, facts and receipt are saved in one change, after checking that nothing
   the scene relied on has changed.

Planning is one setting, on by default. The reasons:

- Facts recovered from finished prose were a large loss in `story-memory-bench`,
  so the scene states them before it is written.
- A contradiction found before the prose costs one short call. Found afterwards it
  costs the whole scene.
- It usually costs two more model calls for each scene, one to list the facts and
  one to finish, and never more than six. On local hardware a writer may want speed instead, so it can be
  turned off. The scene is then written from the brief and settles nothing.

Choices:

- **Late answers are refused, not flagged.** A fact about the scene's people and
  things that changed during generation may be wrong in the prose, and the writer
  would have to find where. Facts about others, and facts that start in a later
  scene, change nothing.
- **A failed plan keeps the old draft's facts.** They are shown in the prompt as
  already planned. A plan cut short replaces only the facts it has a new value
  for. A finished plan replaces them all.
- **The brief in the prompt has no fixed length.** All parts of the prompt share
  one budget, because a short scene leaves room that a long script needs.
- **The recap after each scene is gone.** No prompt used it.

Step 4 of "Writing a scene" above is half built. Code checks the writer's lines. No
model checks the finished prose against the plan, so a scene can still fail to say
what it settled.

## How we will know

Nothing here is proven until models run. With the same model and token budget,
compare on the fill-in benchmark:

1. whole script in the prompt, no memory;
2. plain search tools;
3. the brief alone, no tools;
4. the brief with these tools;
5. the brief with tools that return unrelated results.

If 4 does not beat 3, the tools are not earning their cost, and the brief ships
alone. If 3 does not beat 1, the memory is not. Swap models only with the design
held fixed, so gains from each stay separate.

Measured without models: wrong-time facts returned (must be zero), brief size and
build time, and whether each tool error can be acted on.

## Research notes

Secondary reading from 2026-12-24; figures are as their authors report them.

- Graph tools against embedding search: arXiv 2610.33958 (one author; code tasks).
- Four-tool navigator with a separate reader: arXiv 2611.37204 (author-run).
- Typed story graph for fiction: arXiv 2607.05577. It beat a general temporal
  graph 0.625 to 0.516 on public data and has no full-context comparison.
- llama.cpp issues to re-check before relying on tool calls: #35022 (Gemma 4),
  #34529 and #34331 (Qwen4), #35250 (Glimmer), #35796 (tools with a schema).
