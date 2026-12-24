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
- Have the AI write a scene from one jotted line. A note is no longer needed.
- Have the AI write every missing scene, or one act or sequence, in story order. It
  shows progress, can be stopped, keeps what is finished and lists what it skipped.
- "To check" lists places where the story disagrees with itself or the AI wants
  something else. Keep yours, take the AI's, or write your own answer.
- See what the AI decided in a scene, correct or remove it, and see which other
  scenes that touches.
- Scenes that may no longer fit after an edit say what changed. Write one again or
  say that it still fits.
- Choose whether the AI works out a scene's decisions before writing it. The amount
  it reads at once comes from a local model's own server when it reports one.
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
- When the AI does not write a scene, the message says why and what to do next.
- Pumas is now used from its v0.9.0 release tag instead of a pinned sibling
  checkout. SQLite access moves to `rusqlite` 0.44 to match it.

### Fixed

- A new project no longer replaces an existing project with the same name.
- A line break at the end of a line is no longer lost when the script is reopened.
- Undoing an edit no longer leaves other scenes marked as needing review.
- AI settings open on the settings in use, so saving no longer replaces them with
  defaults.
