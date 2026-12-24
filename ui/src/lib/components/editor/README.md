# ui/src/lib/components/editor

## Purpose
This directory contains the scene details panel: the note a clip carries, writing the rest with AI, planning, placement, and the review of text whose sources changed. The screenplay itself is written in `../pages`.

## Contents
| File/Folder | Description |
|-------------|-------------|
| `createSelectedTimelineChild.ts` | Existing canonical create-child command and guarded selection after acknowledgement. |
| `createSelectedTimelineChild.svelte.test.ts` | Delayed selection, same-ID session reset and unmounted editor acknowledgement regressions. |
| `SceneDetails.svelte` | The panel beside the page: the selected clip, anything to check in it, and what it decided. The parts are in `../review`. |
| `SceneGeneration.svelte` | The one button that asks the AI to write, what it needs and keeps, and why it did not write, with the next step. |
| `SceneGeneration.ssr.test.ts` | A line or a note is enough, and every refusal names a next step. |
| `BeatEditor.svelte` | The selected clip: note, generation, planning, neighbours, name and timing. |
| `contextRequestLifecycle.ts` | Exact committed Notes/node/script-revision cache identity, loading cleanup and stale-response guards. |
| `contextRequestLifecycle.test.ts` | Exact Notes edits, Notes ABA, manual Refresh interleavings, read failures and empty/selection invalidation. |
| `BeatChildContext.svelte` | Context panel for child nodes, including parent, siblings, and adjacent parent-level nodes. |
| `BeatEditorHeader.svelte` | Clip name, whose words it holds, lock and add-child controls. |
| `BeatPlanningActions.svelte` | Parent-node child-planning action controls. |
| `AiPromptPreview.svelte` | Raw AI prompt context preview. |
| `ScriptBlockTypeEvidence.svelte` | Original/current owned screenplay type and exact consumed text in targeted review. |
| `ScriptImpactReview.svelte` | Targeted provider preview and existing propagation proposal text review with explicit accept/reject actions. |
| `ScriptTimelineNotesEvidence.svelte` | Exact original/current selected clip Notes and owned revision disclosure in targeted review. |
| `ScriptTimelineNotesEvidence.ssr.test.ts` | Exact Unicode/whitespace, clearing, ABA, unknown receipt and Notes cause rendering. |
| `ScriptRecallFacts.svelte` | Explicit up-to-eight baseline fact selection for one new targeted preview, with visible temporal/unknown/omitted limitations. |
| `scriptRecallSelection.ts` | Plain copied field selectors and exact endpoint-name/path receipts; no client prompt values. |
| `scriptRecallDraft.svelte.ts` | Transient target/session/packet-owned selection, bounded toggles and stale-submit refusal. |
| `scriptRecallSelection.fixture.ts` | Synthetic test-only recalled evidence fixture. |
| `scriptRecallSelection.test.ts`, `scriptRecallDraft.client.test.ts` | Selector validation, exact copied custody, target/session retirement and actual browser rune proxy coverage. |
| `ScriptRecallFacts.ssr.test.ts`, `scriptRecallPreview.svelte.test.ts` | Unsupported-evidence rendering and actual command/store draft/pending preservation with labelled fixture data. |
| `scriptImpactNotice.ts` | What changed since a scene was written: `whatChanged` in the writer's words, and `scriptImpactCauseLabel` with the exact input for the detailed review. |
| `ChildPlanReview.svelte` | Explicit timeline-plan preview, proposed outlines and exact saved screenplay/Bible evidence. |
| `ChildPlanBibleEvidence.svelte` | Historical consumed Bible fields/revisions, node names, effective timed facts, unresolved identities and untimed graph connections; no current-state fetch. |
| `ChildPlanBibleEvidence.ssr.test.ts` | Original receipt rendering, safe values, absent/empty evidence, timed unknowns and typed graph/fact provenance. |
| `childPlanReview.svelte.ts` | Transient review lifecycle; no generation-time apply, guarded selection/session continuations and exact acceptance retry. |
| `childPlanReview.svelte.test.ts` | Pending-only generation, explicit accept, retired continuations and uncertain acknowledgement regressions. |
| `childPlanReview.client.test.ts` | Actual client-compiled controller recovery of reactive proposals, original evidence and explicit immutable acceptance. |
| `ChildPlanReview.ssr.test.ts` | Explicit acceptance and saved evidence presentation with safe text rendering. |
| `ScriptFactReconciliation.svelte` | Explicit saved-edit analysis and existing fact-proposal before/after review with accept/reject. |
| `scriptFactReview.svelte.ts` | Transient fact-analysis retry identities and scoped decision commands without changing saved text or drafts. |
| `scriptFactReview.svelte.test.ts` | Rendered fact/source evidence, exact retries, draft preservation and retired-owner responses. |
| `scriptFactReview.client.test.ts` | Actual client rune state, exact retry and late saved-edit refusal regression. |

## Problem
The app needs focused editing surfaces where timeline selection, AI generation, and projection-backed script review stay coordinated.

## Constraints
- Editor interactions depend on shared stores and backend events.
- Editor Svelte components stay below the preferred size threshold documented in `ADR-001`.
- Keyboard and accessibility behavior must remain intact across split points.

## Decision
Keep the panel closed until the writer asks for it, with the note and the generate button first and everything else behind headings. Keep `BeatEditor.svelte` as the orchestration entrypoint and split header, context, planning actions, notes, and prompt preview into focused components. Remove unused legacy planning components once durable backend child plans own planning state.

## Alternatives Rejected
- Splitting the editor during the standards pass: rejected because behavior correctness and accessibility fixes had higher priority.

## Invariants
Optional recalled facts belong to a new preview of its explicit target block.
The selector uses the shared displayed recall packet and retires selection on
packet/target changes; submit also reads the current editor session before use.
At most eight resolved baseline facts from unspecified-time recall are eligible.
Snapshot-backed, unresolved, omitted and unknown-name evidence is visibly
unavailable. Paths supplied with related facts remain untimed associations.
Requests carry identities/expected revisions and copied name/path receipts, not
client values. Existing scene context remains unchanged, and no normal generation
or batch action receives recall automatically. Existing saved-text, per-block
draft, proposal and acceptance owners remain authoritative.


- Plan actions are available on selected clips with a child level. Generation presents the durable pending plan without applying it. Only Accept timeline plan calls the existing validated children command; saved screenplay and author drafts are untouched. Refused plans retain their preview and error. Saved plans reads the existing child-plan projection, lists every pending plan for the selected clip, and reopens only the plan the writer chooses. Applied/rejected plans are excluded. Recovery never generates or applies material, infers a newest plan from timestamps, or replaces an active preview or uncertain acceptance. Retired selection/session/read continuations cannot repopulate the review surface. Project-switch recovery remains deferred.

- Screenplay context changes use the existing Needs review and targeted proposal
  controls. What changed identifies scenes entering/leaving the captured window;
  the saved block and any active manual draft stay under existing save/accept
  guards. A context cause does not authorize automatic replacement.
- Review targets the block identified by the generation impact. Display current
  and exact proposed text; accept/reject explicitly and refresh the canonical
  script projection afterward. Unsaved page text belongs to `$lib/pages` and is untouched.
  A refusal keeps the proposal available for rejection or a fresh preview.
- Timeline selection remains the single source of truth for the active editor node.
- AI generation state remains transient frontend state; durable script text is read from script document projections.
- Needs review is supplied by the backend projection and rendered alongside
  authored text. It provides no automatic edit, proposal acceptance or dismissal
  command. Deleted-source excerpts retain consumed evidence for human review.
- A generation saves the page first. A refusal saves nothing, and the panel shows
  the backend's message with "Generate again".
- The note is saved when its field loses focus, through the existing exact draft
  owner. Its status line is always present, so saving never moves the controls
  below it. Conflicts, unknown results and locks each say what to do.
- Clearing notes or selection invalidates the pending context request and clears
  loading immediately. Older successes, failures and finally callbacks cannot
  restore stale context or clear the loading state of a newer request.
- Nonempty committed Notes changes also invalidate that same prompt request owner,
  even when the selected node and screenplay revision are unchanged. Compare exact
  Notes, including Unicode and whitespace; discard the older preview while the
  canonical read is pending or unavailable. Notes ABA and overlapping manual
  Refresh retain the existing request-ID admission. This is read-only cache
  propagation; screenplay/draft/proposal owners and acceptance are unchanged.
- Future decomposition preserves current user-facing editor workflows.

## Revisit Triggers
- A change touches both prompt-context rendering and script editing in the same component.
- Another editor mode needs only a subset of the current `BeatEditor.svelte` responsibilities.

## Dependencies
**Internal:** `ui/src/lib/stores`, `ui/src/lib/api.ts`.
**External:** Svelte.

## Related ADRs
- `ADR-001` decomposition baseline for `BeatEditor.svelte`.

## Usage Examples
```svelte
<BeatEditor />
```

## API Consumer Contract
- None identified as of 2026-03-08.
- Reason: these are internal UI components.
- Revisit trigger: editor panels become plugin points or external package exports.

## Structured Producer Contract
- None identified as of 2026-03-08.
- Reason: editor components consume server/store contracts rather than publishing them.
- Revisit trigger: the editor starts emitting reusable saved templates or machine-consumed schemas.

### Bible fact review causes

ScriptImpactNotice and ScriptImpactReview show consumed Bible field changes with
their part/key identity through the existing preview, reject and explicit Accept
update surface. A Bible change refreshes the canonical screenplay projection and
invalidates prompt context. This surface preserves existing authoring draft owners
and never replaces saved screenplay on a fact edit or a preview response.


Selected-parent authoring exposes Add Scene (or the corresponding child level)
through the existing canonical create-child command, then selects only that
acknowledged child. createSelectedTimelineChild retains the user's later selection
and existing editor session generation across delayed acknowledgements/unmounts.
The backend derives child hierarchy and placement; frontend controls do not create
an alternate story owner. Immediate generation admission errors clear streaming
state and remain visible without discarding authored screenplay drafts.

ScriptImpactNotice distinguishes Bible membership ContextChanged causes from screenplay continuity changes. Existing preview and explicit acceptance remain the only proposal replacement path; saved human text and retained drafts are preserved.

- Bible facts used for this plan displays the original optional public receipt. Recorded empty context is distinct from absent legacy evidence. Untimed field revisions come only from matching recorded node/part/field inputs; timed overrides do not borrow baseline revision custody. Review does not refresh Bible values or alter acceptance payloads, canonical screenplay, drafts or facts.

Screenplay impact review identifies consumed Bible relationship changes and shows
the original relationship evidence supplied to each preview. Existing preview,
Reject and explicit Accept update controls retain their canonical behavior.

Consumed Bible names use the existing screenplay impact notice and targeted
review controls. A name change/removal displays its historical excerpt. A preview
shows the exact captured names and revision IDs under “Names used for this
preview”; saved blocks and manual drafts are preserved until explicit acceptance.

TimelinePlacementEditor exposes exact start/end seconds and explicit Apply placement. Its transient per-node session draft retains entered times through selection/panel changes. It captures only canonical range_read receipts, refuses imprecise input, keeps immutable payload/ID on uncertain acknowledgement and requires explicit discard/reload to adopt a fresh base. Known native pre-commit refusals retain editable input. Existing screenplay drafts, targeted preview and explicit acceptance remain unchanged; presentation time never infers fictional time.


## Consumed arc review evidence

Known-empty Description applicability uses the same review surface.
`ScriptArcEvidence` labels original omitted prose separately from consumed arc
fields and shows the exact current description and both field clocks. Missing
owned history is visibly unknown. The notice says “Story arc description became
available.” Existing Preview update / Reject / Accept update controls retain
manual draft ownership and explicit replacement authority. Clearing/ABA refusal
does not discard the proposal or authored screenplay.

`ScriptArcEvidence.svelte` presents exact original/current tagged arc prompt
fields from the existing targeted proposal receipt. Changed fields, explicit
clearing, deletion authority and unbound history remain distinct. Details retain
full values and source revision IDs. `scriptImpactNotice` labels per-field arc
causes; `story_changed` invalidates prompt context and rereads canonical screenplay
impact/context projections without patching saved text or author drafts.

Decision: reuse the existing Preview update / Accept update flow, with explicit
acceptance as the sole replacement action. A new proposal store or inferred arc
consumption is unnecessary and would weaken existing source custody.

Selected timeline Notes use this same review/acceptance owner.
`ScriptTimelineNotesEvidence` displays original/current exact text and revisions,
distinguishing cleared Notes, unbound history and missing original consumption.
Notes-specific causes select the ordinary Preview update path; the existing
NodeUpdated queue refreshes impact/context while preserving edit/placement drafts.
No preview, notes save or evidence display replaces saved screenplay. Only explicit
Accept update installs the selected block and its current consumed lineage.
Ancestor/sibling prose and other timeline fields remain separate scope.

Ancestor Notes review reuses `ScriptTimelineNotesEvidence` in the existing selected
screenplay update proposals. Each proven consumed ancestor displays its exact
original/current Notes and owned revisions, with explicit removal evidence when
available. The impact notice distinguishes ancestor Notes from selected clip Notes
and context membership. Preview, rejection, acceptance and manual draft ownership
retain the existing controllers; displaying evidence never writes saved text.


`TimelineTitleEditor` provides ordinary canonical title saving. Its editor-session
owner preserves drafts through navigation and retries immutable uncertain writes.

`ScriptTimelineTitleEvidence` shows original/current changed consumed names or
owned removal. Unchanged supplied titles remain bound to the proposal. Existing
Preview update and Accept update remain separate replacement actions.
