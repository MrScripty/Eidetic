# Eidetic

Shape knowledge and context with clips you can move, resize and split.

Eidetic is a local-first, clip-based knowledge graph. Clips place information and relationships in time, letting you shape what a selected moment draws on and what it produces. Scriptwriting is one application of that model.

The current Tauri desktop workspace brings together a timeline, screenplay editor and story bible. Its Rust backend owns project state, persistence and context assembly.

![Eidetic screenplay editor and six-scene timeline](docs/reports/native-workflow-acceptance/screenplay-timeline.png)

*Screenplay and timeline in the native app. [More views](docs/reports/native-workflow-acceptance/README.md).*

## Run from source

Use Node.js 24.12.0, Rust 1.92.0 and your platform's Tauri native prerequisites. Cargo fetches the Pumas library itself, from its v0.9.0 release tag:

```bash
git clone https://github.com/MrScripty/Eidetic.git
cd Eidetic
./launcher.sh --install
./launcher.sh --build
./launcher.sh --run
```

To build against a local Pumas checkout, see [dependency setup](docs/dependency-governance.md#external-pumas-dependency).

The launcher installs frontend dependencies and Git hooks. It keeps application state under `.launcher-state/` by default, and `--run` starts the frontend server for the desktop webview. It does not start the old browser application.

For a release binary:

```bash
./launcher.sh --build-release
./launcher.sh --release-smoke
./launcher.sh --run-release
```

The smoke checks backend startup without opening a window. It requires the release build above.

## Current scope

Local project editing, screenplay and story-bible saves, and timeline placement have native acceptance evidence. Real-model generation, embedding retrieval and model lifecycle remain separate integration work.

The main editor timeline remains usable, but the separate native graph and timeline renderers cannot both be started in one process. Restart the app before switching native renderer owners. See [the renderer limitation](docs/reports/native-workflow-acceptance/README.md#native-renderer-limit).

## Develop

```bash
./launcher.sh --test
```

This runs Rust tests and frontend lint, formatting, type checks and tests. See the [documentation index](docs/README.md), [frontend scripts](ui/package.json) and [decomposition baseline](docs/adr/ADR-001-decomposition-baseline.md).

[MIT License](LICENSE).

