# ray-task for agents

The desktop app, command line and MCP server use the same local SQLite database. Run `ray-task` without arguments to open the desktop. Commands and `ray-task mcp` also work without a display.

Use the same build for all three. To build from source, run `cargo build --release --locked -p ray-task` and use the executable in `target/release`. Close older desktop versions before the first command. Opening an older database creates a backup and upgrades the schema. Older binaries cannot open the upgraded database.

## Try it in isolation

In a POSIX shell, use a fresh directory for a test run. Omit the first line to work on your usual list.

```sh
export RAY_TASK_DATA_DIR="$(mktemp -d)"
export RAY_TASK_AGENT=codex-backend
ray-task add "Implement authentication" --json
ray-task start 1 --json
ray-task log 1 "Added a login test" --file tests/login.rs --commit abc123 --branch feat/login --pr "#42" --json
ray-task block 1 "Waiting for review" --json
ray-task context 1 --json
ray-task unblock 1 --json
ray-task complete 1 --json
ray-task history 1 --today --json
```

Use the ID returned by `add` in an existing database. Pass the same data directory to every process that should share this list. Unset `RAY_TASK_DATA_DIR` to return to the default list.

## Commands and tools

Append `--json` to a task command to get a JSON object on stdout. Failures return a nonzero exit code and a JSON object with an `error` string on stderr. Quote multiword values. Use `ray-task --help` for the short reference.

| Command | MCP tool | Result |
|---|---|---|
| `projects` | `ray_task_projects` | `projects` array of project IDs and names |
| `create-project NAME` | `ray_task_create_project` | Project ID and name. Reuses an existing unique match, ignoring case. |
| `list [--project NAME_OR_ID] [--status STATUS]` | `ray_task_list` | `tasks` array, including completed tasks by default |
| `get ID` | `ray_task_get` | Task with notes, dates, project, owner, completion author, tag names and IDs |
| `context ID [--limit N]` | `ray_task_context` | Current `task` and newest `events` for it, 20 by default, up to 1,000 |
| `add TITLE [--project NAME_OR_ID]` | `ray_task_add` | New task in the inbox or an existing project |
| `update ID [options]` | `ray_task_update` | Task after applying all supplied changes in one transaction |
| `start ID` | `ray_task_start` | Task claimed by the caller |
| `block ID REASON` | `ray_task_block` | Keeps your claim and records why the task is blocked |
| `unblock ID` | `ray_task_unblock` | Clears the reason and returns your task to `in_progress` |
| `release ID` | `ray_task_release` | Task available to another agent |
| `complete ID` | `ray_task_complete` | Completed task with the claim cleared |
| `reopen ID` | `ray_task_reopen` | Open task |
| `log ID MESSAGE [--git or --repo DIR] [--file PATH]... [--branch NAME] [--pr REF] [--commit REF]` | `ray_task_log` | Saved progress event including `id` and `at`, as returned by history |
| `history [ID] [--today] [--limit N]` | `ray_task_history` | `events` array, newest first, 100 by default, up to 1,000 |

The status filter accepts `open`, `in_progress`, `blocked`, `done` or `all`. Open tasks are available to claim. Project names are case insensitive. Use the numeric ID if a name is ambiguous. History uses UTC timestamps and `--today` uses the computer's local day.

### Edit task details

Use `ray_task_create_project` with `{"name":"Store"}` and pass its ID as a string in the `project` argument to `ray_task_add`. Both `add` and `update` accept notes, due dates, times and tags. This example updates an existing task with `ray_task_update`.

```json
{"id":42,"title":"Verify checkout","notes":"Include mobile","due_date":"2027-03-10","due_time":"09:30","tags":["QA","web"]}
```

The same change from the command line looks like this.

```bash
ray-task update 42 --title "Verify checkout" --notes "Include mobile" --due-date 2027-03-10 --due-time 09:30 --tag QA --tag web
```

- Omitted fields keep their values. If the task has an owner, only that agent can edit it. A rejected change leaves all fields and history untouched.
- Use local dates and 24-hour times. A time requires a date. Set `due_time` to `null` to clear the time or `due_date` to `null` to clear both. Use an empty string for these options on the CLI. Empty notes clear the text.
- Tags belong to projects. Pass either `tags` with names to reuse or create, or `tag_ids` with existing IDs from the same project. Both replace the full set. Use an empty array or `--clear-tags` to remove all tags from the task.
- An unclaimed task can be completed directly. Completion clears `claimed_by` and records `completed_by`. Repeating `complete` preserves the original author. Reopening clears the field and keeps the completion in history. Older tasks imported without an author show `import`.

## Desktop activity

The clock in the list header opens the latest 100 events across all tasks, including completed and deleted items. Select a task title in the feed to see its history. Press `Ctrl+H` to show activity for the expanded or selected task, or the full feed if nothing is selected. Use the arrow keys to scroll and `Esc` to close. The desktop displays local time.

While a task is claimed, the list shows its owner's latest progress or the current reason for a block. A new claim starts with a clean summary. Earlier progress remains in the history. Only the owner can block or unblock the task. Releasing or completing clears the block.

Enable **Configurações → Agentes → Notificações de agentes** for desktop notifications on blocks and completions from the CLI or MCP. These are off by default. Alerts include the task title and require the app to be open. Delivery depends on the system's notification settings and the availability of `notify-send` on Linux, `osascript` on macOS or Windows PowerShell on Windows.

## Working with other agents

1. Choose a stable, distinct name for each worker. Pass `--agent NAME` on writes, set the MCP `agent` argument or use `RAY_TASK_AGENT`. Explicit names take precedence. The fallback is `cli` or the MCP client's name.
2. Check `list --status open` and call `start` before beginning work. If another agent holds the claim, pick a different task. Repeating `start` as the same owner is safe.
3. Use `log` for milestones or handoff notes. Pass `files` as a list of paths, and `branch`, `pr` and `commit` as strings. You can also [capture Git references](#capture-git-references) with the optional `repo` argument.
4. Call `block` with a `reason` when a decision is pending. At the start of the next session, read `context` and call `unblock` when ready to resume.
5. Finish with `complete` or use `release` for a handoff. Claims persist across restarts. To recover an abandoned claim, release it using its recorded name. Desktop users can always complete tasks.
6. On a timeout, check `history` before repeating a write. Repeating `add` or `log` can create duplicates. Reads show the last committed database state.

## Capture Git references

Run the first command inside your working tree or use the second from another directory.

```sh
ray-task log 1 "Login tests passed" --git --file tests/login.rs
ray-task log 1 "Ready for review" --repo "/work/login service" --pr "#42"
```

For MCP, pass the **absolute working directory** to `ray_task_log`. The server may start outside the agent's project.

```json
{"id": 1, "message": "Login tests passed", "repo": "/work/login service", "files": ["tests/login.rs"]}
```

The caller reads the current branch and full HEAD commit with local Git. A detached HEAD gives only a commit. A new branch without a first commit gives only its name. A PR number is included when exactly one local `refs/pull/<number>/head` points to that commit. If those refs are missing or ambiguous, supply `--pr` or `pr`. Explicit references take precedence.

The response and history include the resulting references. The lookup directory is discarded. File paths are recorded as supplied, and file contents are never read. No fetch or GitHub login is needed. If the directory is invalid or Git is unavailable, the command fails before writing progress. Omit `--git`, `--repo` and MCP `repo` to skip Git entirely.

## Connect an MCP client

For Claude Code and Codex on Linux or macOS, register the local executable with each client. Run these commands only for clients you trust with your tasks.

```sh
claude mcp add --scope user --transport stdio ray-task -e RAY_TASK_AGENT=claude-code -- "$(command -v ray-task)" mcp
codex mcp add ray-task --env RAY_TASK_AGENT=codex -- "$(command -v ray-task)" mcp
```

Check the registrations with `claude mcp get ray-task` and `codex mcp get ray-task`. Start a new client session and call `ray_task_list` to verify access.

For clients that accept an `mcpServers` JSON configuration, use the following entry. Replace the command with an absolute executable path if the client has a different PATH.

```json
{
  "mcpServers": {
    "ray-task": {
      "command": "ray-task",
      "args": ["mcp"],
      "env": { "RAY_TASK_AGENT": "codex-backend" }
    }
  }
}
```

The server uses standard input and output. It exposes the tools above through `tools/list` and `tools/call`. For example, pass `{"id":1,"message":"Login tested","files":["tests/login.rs"],"commit":"abc123"}` to `ray_task_log`. IDs and limits are integers. The project argument is a string. Successful results include JSON text and `structuredContent`. Check `isError` before acting on a tool result.

## Windows desktop with agents in WSL2

### V4 portable preview

Extract the entire Windows x64 preview ZIP into a permanent folder such as `C:\RayTask-V4`. Leave `RAY_TASK_DATA_DIR` unset. Launch `ray-task.exe` to open the preview inbox. Its default list lives in `%APPDATA%\ray-task-preview`, separate from the stable app. Run `Testar-WSL.cmd` to check interoperability using the default WSL distribution, Python 3 and Git. The test uses temporary data and leaves client registrations unchanged.

To register the preview, run these commands inside the WSL distribution where the clients are installed.

```bash
cd /mnt/c/RayTask-V4
python3 test-wsl.py --setup both
```

Use `codex` or `claude` in place of `both` for a single client. Setup runs the diagnostic again before registering `ray-task-preview`. Existing entries are preserved. Open new client sessions and explicitly select `ray-task-preview` when testing. Ask Codex to create and claim a task, then ask Claude Code for its context. Check the same owner in the preview inbox. To disconnect, use `codex mcp remove ray-task-preview` and `claude mcp remove --scope user ray-task-preview` in that distribution.

### Standard Windows installation

Use the **Windows executable** for both MCP clients inside WSL2. It runs under your Windows account and opens the same list as the desktop, even when the window is closed. With the window open, writes go through the desktop and update the list in place. Communication uses standard input and output. No network service or separate Linux installation is required.

In the WSL2 distribution where your agents run, locate the installed executable. For a portable download, set `exe` to the actual path under `/mnt/c` instead. Check that the build lists `mcp --wsl` support before registering it.

```bash
exe="$(command -v ray-task.exe || printf '%s' '/mnt/c/Program Files/ray-task/bin/ray-task.exe')"
"$exe" --help | grep -- --wsl
```

If the check prints nothing, update the Windows build or correct the path first. If Windows programs cannot run at all, check [WSL interoperability](https://learn.microsoft.com/en-us/windows/wsl/filesystems#run-windows-tools-from-linux). Keep the default data directory. Opening the Windows database directly from Linux or forwarding a Linux `RAY_TASK_DATA_DIR` through `WSLENV` can lead to locking problems or a separate list.

With Python 3 and Git in WSL2, the V4 MSI and ZIP include a setup script beside the executable. Run it from the distribution where your clients are installed.

```bash
python3 "$(dirname "$exe")/test-wsl.py" "$exe" --setup both
```

Choose `codex` or `claude` for a single client. Omit `--setup both` for a diagnostic with temporary data only. Existing registrations are preserved. For a manual setup, register each trusted client **from WSL2**. If `ray-task` is already registered, inspect its configuration first and update the existing command and arguments. These commands are for a new registration.

```bash
codex mcp add ray-task -- "$exe" mcp --wsl "$WSL_DISTRO_NAME" --agent codex
claude mcp add --scope user --transport stdio ray-task -- "$exe" mcp --wsl "$WSL_DISTRO_NAME" --agent claude-code
```

Start fresh sessions and compare `ray_task_list` with the desktop. To verify live updates, create a test task in the desktop, ask Codex to claim it and ask Claude Code to read its context. The desktop and Claude Code should both show `codex` as the owner. The server's `--agent` overrides `RAY_TASK_AGENT` and the client name. An explicit tool argument still takes precedence.

For `ray_task_log`, pass a Linux path such as `/home/ana/projects/store` in `repo`. The server uses `wsl.exe` to run Git in the configured distribution. Only this optional lookup requires Git in WSL. An invalid path or failed lookup leaves the history unchanged. Other calls stay in Windows. Register again if the distribution name or executable path changes.

For a disposable end-to-end check from a source checkout in WSL2, run `python3 scripts/test-wsl.py "$exe"`. The script verifies a temporary Windows database before writing, creates a temporary Linux Git repository and checks project creation, editing, ownership, history, Git references and who completed the task via MCP and the Windows CLI. It leaves your client registrations unchanged.

## Local data and privacy

Agent names are coordination labels. Any client with access to this executable and database can read tasks and act under any name. Connect trusted clients only. They may send tool results to their model provider.

The local history retains titles, activity, progress messages, paths, branch names, PRs and commit references after a task is deleted. Existing tasks contribute their known creation and completion times with the actor `import`. Desktop events use `desktop`. The history does not reconstruct earlier edits or the contents of files.
