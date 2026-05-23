# Bevy 0.18 Text Editor Experiment Report

## Summary

The standalone experiment now validates the architecture shape for a pure Bevy
text surface:

- Native Bevy window shell.
- Local Fountain loading from ignored screenplay fixtures.
- Generated screenplay and novel stress fixtures.
- Semantic screenplay/prose document blocks backed by `ropey`.
- Bevy-independent layout cache with visible range calculation.
- Fixed-size Bevy text entity pool for visible lines plus overscan.
- Basic caret, editing, script switching, and selection behavior.
- Runtime debug metrics for frame, layout, render update, block, line, visible
  line, and entity counts.

The experiment is implemented on branch `bevy-text-editor-experiment` under:

```text
experiments/bevy-text-editor-018/
```

## Evidence

Verified from the experiment directory:

```bash
cargo fmt --check
cargo check
cargo test
cargo check --release
```

Current unit coverage:

- 15 tests across document editing, Fountain parsing, layout, visible ranges,
  and generated fixtures.

Runtime window smoke status:

- `cargo run` compiles, but this command environment cannot open a native
  window because `winit` fails with `XOpenDisplayFailed`.
- Manual desktop validation is still required for actual scroll feel, typing
  latency, selection feel, and visual correctness.

## Findings

- Bevy can own the experiment boundary cleanly as a nested standalone Cargo
  workspace without touching production Eidetic crates or launcher flows.
- The right shape is document/layout state as plain Rust data, with Bevy ECS
  entities treated as disposable render projections.
- Virtualization is in place: the renderer uses a fixed pool of 72 text
  entities instead of spawning one entity per document line.
- Bevy 0.18.1 declares Rust 1.89 as its MSRV. Existing production Bevy crates
  already depend on Bevy 0.18.1 while the root workspace advertises Rust 1.85,
  so the root MSRV needs a follow-up decision if Bevy 0.18.1 is production
  authoritative.
- Whole-document layout recompute after edits is acceptable for this first
  spike but must be measured against large scripts before promotion.
- The parser is intentionally conservative. It preserves ambiguous converted
  PDF lines as action text rather than losing them to diagnostics.

## Recommendation

Continue evaluating a Bevy-native text surface as a serious option, but do not
promote it into production yet.

The experiment has enough structure to justify manual runtime testing in a
desktop session. The next decision should be based on observed behavior with the
real screenplay fixtures and generated novel stress fixture:

- Scroll smoothness.
- Typing latency after whole-document layout recompute.
- Caret hit-testing accuracy.
- Selection feel across wrapped lines and block boundaries.
- Whether Bevy text measurement/rendering is good enough without a separate
  text shaping/layout engine.

If desktop testing is positive, the likely production direction is:

- Bevy-native editor/viewer for domain-specific screenplay/novel surfaces.
- Keep document and layout logic independent from Bevy.
- Add a production integration plan and ADR before wiring into Eidetic.

If desktop testing shows text measurement, selection, IME, or edit latency
problems, keep Bevy for graph/timeline/realtime surfaces and evaluate a native
text stack such as GPUI or Iced for long-form text.

## Follow-Up Gates

- Run the experiment in a desktop session and capture metrics for the largest
  real screenplay plus both generated stress fixtures.
- Add IME, clipboard, undo/redo, and accessibility spikes only after basic
  scroll/edit feel passes.
- Decide whether Rust 1.89 is acceptable for Bevy-enabled production crates.
- Add an ADR if the result changes Eidetic's production text-surface strategy.

