# Changelog

All notable changes to Eidetic are tracked in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project uses semantic versioning for release tags.

## [Unreleased]

### Added

- Write the screenplay on one continuous page, with industry layout, page breaks,
  completion of names and places, autosave, undo, find and replace, and a focus mode.
- See which lines are yours and which are the AI's, on the page and per scene.
- Jump to the next unwritten scene with Ctrl+J and jot a line in it.
- Import Final Draft and Fountain files. Export PDF, Final Draft and Fountain.
- Start from a blank script or a feature film template.
- Generating a scene now writes around the text you wrote. Your lines keep their
  exact words, order and locks, and a scene you have edited can be generated again.
  A draft that repeats or disrupts your text is retried once, then refused without
  changing the screenplay.
- Added standards compliance governance for toolchain pins, release notes, and
  internal package publishing intent.

### Changed

- Deleting a clip that holds screenplay asks first, and deletes that screenplay too.
- Pumas is now used from its v0.9.0 release tag instead of a pinned sibling
  checkout. SQLite access moves to `rusqlite` 0.44 to match it.

### Fixed

- A new project no longer replaces an existing project with the same name.
