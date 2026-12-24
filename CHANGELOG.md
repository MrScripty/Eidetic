# Changelog

All notable changes to Eidetic are tracked in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project uses semantic versioning for release tags.

## [Unreleased]

### Added

- Added standards compliance governance for toolchain pins, release notes, and
  internal package publishing intent.

### Changed

- Pumas is now used from its v0.9.0 release tag instead of a pinned sibling
  checkout. SQLite access moves to `rusqlite` 0.44 to match it.
