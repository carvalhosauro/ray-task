<p align="center">
  <img src="crates/app-slint/assets/icon/ray-task-128.png" alt="" width="96" height="96">
</p>

<h1 align="center">5,000 tasks. 40 MB. Zero accounts.</h1>

<p align="center">
  <b>ray-task</b> is a keyboard-first task manager for people and AI agents.<br>
  Local SQLite, no account, no subscription. Written in Rust.
</p>

<p align="center">
  <a href="https://github.com/carvalhosauro/ray-task/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/carvalhosauro/ray-task/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/carvalhosauro/ray-task/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/carvalhosauro/ray-task"></a>
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-blue"></a>
  <img alt="MSRV 1.92" src="https://img.shields.io/badge/MSRV-1.92-orange">
  <a href="https://slint.dev"><img alt="Made with Slint" src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png" height="20"></a>
</p>

<!-- Demo GIF goes here once recorded (see docs/assets/README.md):
<p align="center">
  <img src="docs/assets/demo.gif" alt="Adding a task, setting a due date and a tag, completing it and switching views, keyboard only" width="820">
</p>
-->

<p align="center"><a href="#install"><b>Install in one line →</b></a></p>

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/carvalhosauro/ray-task/releases/latest/download/ray-task-installer.sh | sh
```

---

## The problem

Your TODO list is a few kilobytes of text. To edit it, you log in, wait for a sync, and hand a browser engine hundreds of megabytes of RAM. Then you pay monthly for the privilege.

ray-task keeps the list in one SQLite file on your disk and opens before you reach for the mouse.

## The numbers

Measured with **5,000 tasks** in the database (RAM measured on Linux with the default software renderer):

| RAM | Switching views | Cold start (open + load) |
|:---:|:---:|:---:|
| **< 40 MB** | **< 2 ms** | **< 150 ms** |

Every number is a test you can run: [`crates/core/tests/perf.rs`](crates/core/tests/perf.rs) and the RAM procedure in [`docs/manual-checklist.md`](docs/manual-checklist.md).

## How it compares

|  | ray-task | Todoist | TickTick | Things 3 | Microsoft To Do |
|---|:---:|:---:|:---:|:---:|:---:|
| Account required | **No** | Yes | Yes | No | Yes |
| Subscription for full features | **No** | Yes | Yes | No (paid app) | No |
| Your data stays on your disk | **Yes** | No | No | Yes | No |
| Open source | **Yes** | No | No | No | No |
| Runs on Linux | **Yes** | Yes | Yes | No | No |
| Price | **Free** | Freemium | Freemium | Paid | Free |

## Keyboard first

| Shortcut | Action |
|---|---|
| `Ctrl+N` | New task in the current view |
| `Ctrl+Shift+N` | New project |
| `↑` / `↓` | Move between tasks |
| `Enter` / `Esc` | Open / close |
| `Ctrl+Enter` | Complete / uncomplete |
| `Ctrl+D` | Due date (in the popover: `H` today, `A` tomorrow, `S` next week, `Delete` no date, or type a time) |
| `Ctrl+T` | Tag (`Enter` uses what you typed, `Tab` accepts the suggestion) |
| `Delete` | Delete (with Undo) |
| `Ctrl+Z` | Undo |
| `Ctrl+1` / `2` / `3` | Today / Upcoming / Inbox |
| `Ctrl+4` … `Ctrl+9` | Projects, in sidebar order |
| `Ctrl+K` | Search tasks, run commands or capture a task |
| `Ctrl+F` | Filter the current view |
| `Ctrl+H` | Recent activity for the selected task or all tasks |
| `Ctrl+,` | Settings |
| `F1` / `?` | Shortcut list |

Right-click a project to rename, recolor or delete it. Click an open tag to remove, rename or delete it.

> The interface is currently in Brazilian Portuguese. Translations are welcome, see [CONTRIBUTING](CONTRIBUTING.md).

### Command palette

Press `Ctrl+K` or click **Buscar** to search open tasks across projects, switch lists or run commands. Type a few letters in order, even without accents. Use `↑` and `↓` to move, `Enter` to open the selected result and `Esc` to go back.

For quick capture, type `Revisar checkout amanhã 14h #backend`. The creation row previews the title, date, time and tags. Press `Tab` to cycle through destinations and `Ctrl+Enter` to create directly. The parser recognizes trailing `hoje`, `amanhã`, `amanha`, `14h`, `14h30` and `14:30`. Choose a project to save hashtags as tags. Other lists keep them in the title. Use `Ctrl+N` for a literal title.

`Ctrl+K` works while ray-task has focus. For a global shortcut on KDE Plasma (with `gdbus`) or Windows (default profile), open **Configurações → Paleta de comandos** and choose `Ctrl+Alt+K` or `Ctrl+Alt+R`. The default is **Desativado**. If another app uses the same keys, try the other combination.

On other desktops, bind the executable's absolute path with `--palette` in your system settings. The compact palette reuses a running window for the same data directory. Press `Esc` to minimize that window or close a standalone palette. Your desktop controls which window gets focus next.

## CLI and MCP

Share a task list with local agents through the command line or MCP. The desktop shows who is working on each claimed task, their latest progress and any blocker. Open the clock in the list header for recent activity or press `Ctrl+H` for the selected task. Agents can create projects, update task details and read `context` when they resume work. Completed tasks include `completed_by` so another agent can see who finished them.

```sh
ray-task list --status open --json
ray-task start 42 --agent codex
ray-task log 42 "Login tests passed" --agent codex --file tests/login.rs --branch feat/login --pr "#7"
ray-task context 42 --json
ray-task complete 42 --agent codex
ray-task history --today --json
```

Replace `42` with a task ID from the list. Add `--git` to `log` to capture the current branch and commit automatically. MCP clients can pass an absolute working directory as `repo`. See [the agent guide](docs/agents.md) for build instructions, a sandbox example, and MCP client setup.

**Windows desktop with Codex or Claude Code in WSL2** — [Register the Windows executable in WSL2](docs/agents.md#windows-desktop-with-agents-in-wsl2) to share your desktop list and capture Git references from Linux repositories.

## Install

**Linux and macOS**

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/carvalhosauro/ray-task/releases/latest/download/ray-task-installer.sh | sh
```

**Windows**: download the [`.msi` installer](https://github.com/carvalhosauro/ray-task/releases/latest/download/ray-task-x86_64-pc-windows-msvc.msi), or in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/carvalhosauro/ray-task/releases/latest/download/ray-task-installer.ps1 | iex"
```

**From source** (any OS with Rust 1.92+):

```sh
cargo install --git https://github.com/carvalhosauro/ray-task ray-task
```

Then run `ray-task` once from the terminal. On first launch it adds itself to your app menu (Linux) or Start menu (Windows), so after that you can open it like any other app. Set `RAY_TASK_NO_SHORTCUT=1` to skip this. The MSI creates its Start menu shortcut during install.

Prebuilt archives for every platform are on the [releases page](https://github.com/carvalhosauro/ray-task/releases/latest).

<details>
<summary><b>Linux: installing from the downloaded archive</b></summary>

Extract the archive for your architecture from the releases page, then run:

```sh
./install-desktop.sh
```

It copies `ray-task` to `~/.local/bin` and adds the menu entry and icons. No root needed.
</details>

<details>
<summary><b>macOS / Windows: "unidentified developer" warning</b></summary>

Binaries are not code-signed yet.

- **macOS:** `xattr -d com.apple.quarantine ~/.cargo/bin/ray-task`, or right-click → Open the first time.
- **Windows:** in the SmartScreen dialog, click *More info* → *Run anyway*.
</details>

## Where your data lives

| | Database | Log |
|---|---|---|
| Linux | `~/.local/share/ray-task/ray-task.db` | `~/.local/state/ray-task/ray-task.log` |
| macOS | `~/Library/Application Support/ray-task/ray-task.db` | same folder |
| Windows | `%APPDATA%\ray-task\ray-task.db` | same folder |

Before a schema migration, ray-task copies the database to `ray-task.db.bak`. To back up your current data, close the app and copy `ray-task.db`.

## Privacy

Tasks and history stay in your local database. The desktop checks GitHub for new releases once a day. Disable this in **Configurações › Atualizações › Verificar automaticamente**.

CLI and MCP clients can read task data, including notes and activity. A connected AI client may share results with its provider. History retains task titles after deletion. See [local data and privacy](docs/agents.md#local-data-and-privacy).

## Build from source

Linux needs Slint's system libraries:

- Fedora: `sudo dnf install fontconfig-devel libxkbcommon-devel wayland-devel`
- Debian/Ubuntu: `sudo apt install libfontconfig1-dev libxkbcommon-dev libwayland-dev`
- Arch: `sudo pacman -S fontconfig libxkbcommon wayland`

```sh
git clone https://github.com/carvalhosauro/ray-task
cd ray-task
cargo run -p ray-task --release
```

ray-task uses Slint's software renderer by default to stay under 40 MB. For the GPU renderer: `SLINT_BACKEND=winit-femtovg cargo run -p ray-task --release` (about 50 MB more).

## Why this exists

My computer freezes when I open too many Electron apps. A TODO list was one of them: a list of text, eating hundreds of megabytes next to my editor and browser.

So I built the TODO app I wanted. It opens instantly, never asks me to log in, never touches the network, and I never take my hands off the keyboard.

If your machine is old, small, or busy, ray-task is for you.

— [@carvalhosauro](https://github.com/carvalhosauro)

## Contributing

Bug reports, ideas and PRs are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md); setup takes about five minutes.

## License

[MIT](LICENSE). The Inter font is © The Inter Project Authors under the SIL Open Font License 1.1 (`crates/app-slint/assets/fonts/LICENSE.txt`). Built with [Slint](https://slint.dev) under its royalty-free license.

---

<p align="center">
  If ray-task gave you back some RAM, <b>give it a ⭐</b>. It helps other people find it.<br>
  <a href="https://twitter.com/intent/tweet?text=A%20TODO%20app%20that%20runs%20in%2040%20MB%20of%20RAM%2C%20no%20account%2C%20keyboard-first.&url=https%3A%2F%2Fgithub.com%2Fcarvalhosauro%2Fray-task">Share on X</a> ·
  <a href="https://bsky.app/intent/compose?text=A%20TODO%20app%20that%20runs%20in%2040%20MB%20of%20RAM%2C%20no%20account%2C%20keyboard-first.%20https%3A%2F%2Fgithub.com%2Fcarvalhosauro%2Fray-task">Share on Bluesky</a>
</p>
