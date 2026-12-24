# crates/bevy_bible_graph/src

## Purpose

This directory contains the native Bevy story-bible graph renderer, including
projection-to-visual mapping, scene rebuilds, hit testing, command emission, and
optional Winit window integration.

## Contents

| File | Description |
| ---- | ----------- |
| `lib.rs` | Renderer app facade and public exports. |
| `visual.rs` | Projection-to-visual DTO mapping. |
| `visual_3d.rs` | 3D visual snapshot helpers. |
| `workspace.rs` | Combined graph/timeline workspace projection state for the unified renderer migration. |
| `scene.rs` | Bevy scene rebuild logic. |
| `native_render.rs` | Native window, input, camera, text editor, and command systems. |
| `native_text_editor.rs` | Pure native text editor cursor and viewport geometry helpers. |
| `category.rs` | Category color/style helpers. |
| `lib_tests.rs` | Renderer app and native system tests. |

## Problem

The desktop app needs an inspectable native graph renderer without moving graph
projection policy out of backend/core contracts.

## Constraints

- The crate is a leaf renderer crate.
- Native window creation must be separable from headless logic tests.
- Backend projection DTOs remain the source of rendered state.

## Decision

Keep renderer state and Bevy systems together in a leaf crate and expose a
small app facade plus native window helpers to the Tauri host.

The unified workspace timeline visuals in `workspace.rs` are derived from the
backend `TimelineRenderProjection` and stay disposable. Track rows, clips,
labels, relationship lines, affect overlay bars, and active playhead markers
may be rendered by `native_render.rs`, but the timeline graph, clip data,
relationship semantics, affect model, and future mutation commands remain
backend-owned.

### Complection Review

`native_render.rs` remains dense because Bevy system registration, component
markers, scene entities, validated command emission, and camera/window systems
share one renderer-owned ECS vocabulary. Splitting those systems by raw line
count would force readers to chase resource/component invariants across files
without letting them ignore an independent policy.

The text editor cursor and viewport math is extracted to `native_text_editor.rs`
because it is pure geometry/string behavior, has focused tests, and can change
without understanding projection rebuilds, material caching, or command
validation.

`lib_tests.rs` stays together as the renderer acceptance suite. It uses grouped
projection fixture builders at the end of the file so command validation,
visual snapshots, native lifecycle, camera behavior, and text editor scenarios
share one canonical set of graph fixtures.

## Alternatives Rejected

- Rendering the graph entirely in Svelte: rejected because native graph
  interaction and 3D rendering are renderer-owned concerns.
- Moving graph projection into Bevy systems: rejected because backend services
  own read-model construction.
- Splitting native render systems only because the file is long: rejected
  because the current Bevy ECS coupling is renderer-local and the extraction
  would not create an independent ownership boundary.

The graph camera disables tonemapping: this renderer displays authored graph data without requiring the optional tonemapping LUT assets.

## Invariants
- The workspace timeline presentation enum derives `Default` with
  `CameraAnchoredPanel` explicitly designated; its initial mode and serialized
  representation are unchanged. Native Windows allocation must share the same
  `windows` crate types at the wgpu-hal/gpu-allocator boundary; unrelated
  dependencies may retain their own compatible Windows binding versions.

- Renderer commands are validated against the active projection.
- Headless tests must not require display creation.
- Bevy dependencies do not leak into `eidetic-core`.

## Revisit Triggers

- The renderer becomes a reusable package.
- Window lifecycle is unified with the timeline renderer.
- Native text editing grows beyond renderer-local behavior.

## Dependencies

**Internal:** `eidetic-core`.
**External:** `bevy`, `serde`, `thiserror`.

## Related ADRs

- `ADR-002` standards compliance baseline.

## Usage Examples

```rust
use eidetic_bevy_bible_graph::BibleGraphRendererApp;

let renderer = BibleGraphRendererApp::new();
assert_eq!(renderer.projection_node_count(), 0);
```

## API Consumer Contract

- Tauri hosts consume the renderer app and native window helpers.
- The renderer accepts backend projection DTOs and emits backend command DTOs.

## Structured Producer Contract

- Visual snapshots are disposable render projections and must not become
  canonical graph state.
