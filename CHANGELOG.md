# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.4](https://github.com/carvalhosauro/ray-task/compare/v0.1.3...v0.1.4) - 2026-12-23

### Added

- add live agent history, quick capture and Windows integration for WSL2 ([#22](https://github.com/carvalhosauro/ray-task/pull/22))
- add task history, CLI and MCP tools and refresh the desktop icon ([#19](https://github.com/carvalhosauro/ray-task/pull/19))
- *(core)* add background writer with retry and bounded shutdown
- *(core)* add undo for delete, complete and move
- *(core)* add views, counters, due status and text filter
- *(core)* add in-memory store with domain rules
- *(core)* add SQLite schema, migrations, load and apply
- *(core)* add domain model, errors and clock

### Fixed

- land settings, help and update notice on main and repair Cargo.lock ([#12](https://github.com/carvalhosauro/ray-task/pull/12))
- *(core)* log writer send failures and unflushed queue on exit

### Other

- prepare ray-task for open source ([#1](https://github.com/carvalhosauro/ray-task/pull/1))
- add MIT license
- add README and manual release checklist
- fix clippy warnings
- *(core)* add performance budget test for 5000 tasks

## [0.1.3](https://github.com/carvalhosauro/ray-task/compare/v0.1.2...v0.1.3) - 2026-12-22

### Added

- Manage tasks from the command line with JSON output or from Claude Code and Codex with [10 MCP tools](https://github.com/carvalhosauro/ray-task/blob/v0.1.3/docs/agents.md).
- Claim a task, log progress with files and commits, and review its history across sessions. The desktop picks up changes from agents automatically.

### Changed

- Updated the desktop icon in the launcher, taskbar and window switcher ([#19](https://github.com/carvalhosauro/ray-task/pull/19)).
- The first launch backs up and upgrades the local database. Close older versions first and use the same version for the desktop, CLI and MCP server. Older versions cannot open the upgraded database.

## [0.1.2](https://github.com/carvalhosauro/ray-task/compare/v0.1.1...v0.1.2) - 2026-10-07

### Added

- *(app)* add a trash button and hover hint to task rows ([#9](https://github.com/carvalhosauro/ray-task/pull/9))
- *(app)* add a tag suggestion list built on gus-combobox ([#8](https://github.com/carvalhosauro/ray-task/pull/8))
- *(core)* add background writer with retry and bounded shutdown
- *(core)* add undo for delete, complete and move
- *(core)* add views, counters, due status and text filter
- *(core)* add in-memory store with domain rules
- *(core)* add SQLite schema, migrations, load and apply
- *(core)* add domain model, errors and clock

### Fixed

- land settings, help and update notice on main and repair Cargo.lock ([#12](https://github.com/carvalhosauro/ray-task/pull/12))
- *(core)* log writer send failures and unflushed queue on exit

### Other

- prepare ray-task for open source ([#1](https://github.com/carvalhosauro/ray-task/pull/1))
- add MIT license
- add README and manual release checklist
- fix clippy warnings
- *(core)* add performance budget test for 5000 tasks

## [0.1.1](https://github.com/carvalhosauro/ray-task/compare/v0.1.0...v0.1.1) - 2026-10-06

### Added

- *(app)* add menu shortcut on first launch and new icon ([#4](https://github.com/carvalhosauro/ray-task/pull/4))
- *(core)* add background writer with retry and bounded shutdown
- *(core)* add undo for delete, complete and move
- *(core)* add views, counters, due status and text filter
- *(core)* add in-memory store with domain rules
- *(core)* add SQLite schema, migrations, load and apply
- *(core)* add domain model, errors and clock

### Fixed

- *(core)* log writer send failures and unflushed queue on exit

### Other

- extract list logic into gus-list crates ([#5](https://github.com/carvalhosauro/ray-task/pull/5))
- prepare ray-task for open source ([#1](https://github.com/carvalhosauro/ray-task/pull/1))
- add MIT license
- add README and manual release checklist
- fix clippy warnings
- *(core)* add performance budget test for 5000 tasks
