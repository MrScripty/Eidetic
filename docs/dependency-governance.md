# Dependency Governance

Eidetic follows the dependency and release standards in
`developer-tooling/Coding-Standards`. This document records repository-specific
policy, tool ownership, and tracked exceptions.

## Required Checks

Run the dependency gate before release and on dependency-changing PRs:

```bash
scripts/check-dependencies.sh
```

The gate owns these checks:

- Rust security advisories: `cargo audit`
- Rust license, advisory, source, and ban policy: `cargo deny check`
- Rust unused dependency heuristic: `cargo machete --with-metadata`
- Rust duplicate versions: `cargo tree --duplicates`
- Node high/critical advisories: `npm audit --audit-level=high`
- Node duplicate/invalid install state: `npm ls`

`cargo tree --duplicates` is a warning gate because duplicate transitive crates
are often unavoidable in desktop stacks. The output is written to
`target/dependency-checks/cargo-duplicates.txt` for review.

Set `EIDETIC_REQUIRE_DEPENDENCY_TOOLS=1` in CI and release jobs. With that
setting, missing `cargo audit`, `cargo deny`, or `cargo machete` is a failure
instead of a local warning.

## External Pumas Dependency

`eidetic-server` depends on `pumas-library` from a Pumas release tag, declared
once in the workspace manifest:

```toml
pumas-library = { git = "https://github.com/MrScripty/Pumas-Library.git", tag = "v0.9.0" }
```

Cargo fetches it like any other dependency, so no sibling checkout or setup
script is needed. `Cargo.lock` records the exact commit behind the tag, so
builds stay on that commit even if the tag is moved.

To move to a newer release, change the tag, run `cargo update pumas-library`,
and run the ONNX download gate (`scripts/check-onnx-no-download.py`) with the
normal test suite. Pumas and Eidetic share one linked SQLite, so `rusqlite`
must stay on the version line that the Pumas release uses.

To build against a local Pumas checkout, add an override to an uncommitted
`.cargo/config.toml`:

```toml
[patch."https://github.com/MrScripty/Pumas-Library.git"]
pumas-library = { path = "/path/to/Pumas-Library/rust/crates/pumas-core" }
```

The override changes `Cargo.lock`; do not commit that change.

## Script Exchange Dependencies

- `printpdf` 0.3.4 (MIT), without default features, draws the PDF from Eidetic's own
  page layout. It replaces `genpdf`, which laid out text itself.
- `roxmltree` 0.20 (MIT or Apache-2.0) reads Final Draft files. It does not load
  external entities, and DTDs stay disabled because the files are untrusted.
- Courier Prime (OFL-1.1) is bundled in `crates/server/assets/fonts` with its licence,
  so exports do not depend on fonts installed on the machine. It covers Latin text.

## Tracked Exceptions

- Duplicate Rust crates are currently reviewed as warnings. The Bevy, Tauri,
  and Pumas dependency trees intentionally bring overlapping versions of common
  crates such as `serde`, `syn`, `bitflags`, and graphics stack dependencies.
  Consolidation should happen during dependency upgrade work, not as incidental
  feature work.
- `cookie 0.6.0` remains a low-severity finding through SvelteKit's declared
  `^0.6.0` dependency. The static desktop deployment has no Node HTTP cookie
  serializer or server load/form endpoints; application input does not supply
  cookie names, paths or domains. Do not override the producer's dependency
  contract to make the audit count disappear. The frontend dependency owner must
  select a supported parent update before adding server-side cookie handling or
  accepting untrusted cookie metadata. See the exact finding and follow-up in
  [PR29's dependency audit](reports/pr29-dependency-audit.md).

The 2026-10-14 authoring integration carries the exact reviewed frontend repair
from PR29 commit `be03aa1f2b7e6e19da632fac3b2b7eb89ec12c73`, without importing
its Pumas/model lifecycle changes. The security-relevant CI, package manifest,
lockfile and historical audit report match that source. The repair uses compatible
patches, SvelteKit 2.70.3 and coordinated Vitest/coverage 4.1.11, retaining Node
24.12.0 and Vite 6.x. The audit report's previous execution evidence belongs to
PR29; each new authoring integration must run its own checks and source CI.
