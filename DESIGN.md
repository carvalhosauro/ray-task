# Design

## Source of truth

Active · 2026-12-22 · Desktop app, launcher and repository artwork.
See [README](README.md), [original brief](docs/superpowers/specs/2026-10-05-ray-task-design.md),
[theme](crates/app-slint/ui/theme.slint) and [asset guide](docs/assets/README.md).

## Brand

ray-task should feel as immediate as a Mac keyboard launcher. Use a single
decisive checkmark with a forward diagonal. Keep the silhouette readable at
16 px. Avoid text, tiny badges and AI mascots in the icon.

## Product goals

Capture, find and complete tasks locally with minimal delay. Keep the daily
workflow keyboard accessible and independent of accounts or connectivity.

## Personas and jobs

People switch between an editor and the task list to see what remains.
Agents use the [CLI and MCP tools](docs/agents.md) to claim tasks, record progress
and resume work. A compact label in the task row shows who is working on it.

## Information architecture

The sidebar selects Hoje, Próximos, Entrada or a project. The task list
takes precedence over metadata, filters, settings and shortcut help.

## Design principles

Prioritize fast recognition in the launcher and predictable focus in the app.
Keep branding out of the task rows.

## Visual language

Use a dark rounded tile and a warm, folded check for the app icon. In the UI,
keep Inter, compact rows, blue actions and system light/dark colors from
`theme.slint`. Keep the mark static.

## Components

Use the same artwork for the Slint window, launcher, installer and project
previews. Keep action icons in `ui/icons` monochrome and themeable.

## Accessibility

Preserve keyboard navigation and visible focus. Check the icon on light and
dark surfaces. Keep completion identifiable by shape without relying on color
or motion. Decorative images next to the app name have empty alt text.

## Responsive behavior

Check desktop launcher sizes from 16 to 512 px. Test the README at 96 px.
Hover actions should remain reachable by keyboard.

## Interaction states

Keep empty views ready for task creation. Preserve immediate feedback,
undo, error messages and retry actions. Avoid blocking startup on network I/O.

## Content voice

Use short Brazilian Portuguese action labels in the app and English in the README.

## Implementation constraints

Rust and Slint with pre-rendered icons. Keep image generation outside the
build. Check the performance budgets in `crates/core/tests/perf.rs`.
