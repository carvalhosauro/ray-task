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
ray-task log 1 "Added a login test" --file tests/login.rs --commit abc123 --json
ray-task complete 1 --json
ray-task history 1 --today --json
```

Use the ID returned by `add` in an existing database. Pass the same data directory to every process that should share this list. Unset `RAY_TASK_DATA_DIR` to return to the default list.

## Commands and tools

Append `--json` to a task command to get a JSON object on stdout. Failures return a nonzero exit code and a JSON object with an `error` string on stderr. Quote multiword values. Use `ray-task --help` for the short reference.

| Command | MCP tool | Result |
|---|---|---|
| `projects` | `ray_task_projects` | `projects` array of project IDs and names |
| `list [--project NAME_OR_ID] [--status STATUS]` | `ray_task_list` | `tasks` array, including completed tasks by default |
| `get ID` | `ray_task_get` | Task with notes, dates, project, owner and tag IDs |
| `add TITLE [--project NAME_OR_ID]` | `ray_task_add` | New task in the inbox or an existing project |
| `start ID` | `ray_task_start` | Task claimed by the caller |
| `release ID` | `ray_task_release` | Task available to another agent |
| `complete ID` | `ray_task_complete` | Completed task with the claim cleared |
| `reopen ID` | `ray_task_reopen` | Open task |
| `log ID MESSAGE [--file PATH]... [--commit REF]` | `ray_task_log` | Progress entry, separate from the task's notes |
| `history [ID] [--today] [--limit N]` | `ray_task_history` | `events` array, newest first, 100 by default, up to 1,000 |

The status filter accepts `open`, `in_progress`, `done` or `all`. Open tasks are available to claim. Project names are case insensitive. Use the numeric ID if a name is ambiguous. History uses UTC timestamps and `--today` uses the computer's local day.

## Working with other agents

1. Choose a stable, distinct name for each worker. Pass `--agent NAME` on writes, set the MCP `agent` argument or use `RAY_TASK_AGENT`. Explicit names take precedence. The fallback is `cli` or the MCP client's name.
2. Check `list --status open` and call `start` before beginning work. If another agent holds the claim, pick a different task. Repeating `start` as the same owner is safe.
3. Use `log` for milestones or handoff notes. The file and commit fields store the text supplied by the caller. ray-task never opens the referenced files or runs Git.
4. Finish with `complete` or use `release` for a handoff. Claims persist across restarts. To recover an abandoned claim, release it using its recorded name. Desktop users can always complete tasks.
5. On a timeout, check `history` before repeating a write. Repeating `add` or `log` can create duplicates. Reads show the last committed database state.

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

## Local data and privacy

Agent names are coordination labels. Any client with access to this executable and database can read tasks and act under any name. Connect trusted clients only. They may send tool results to their model provider.

The local history retains titles, activity, progress messages, paths and commit references after a task is deleted. Existing tasks contribute their known creation and completion times with the actor `import`. Desktop events use `desktop`. The history does not reconstruct earlier edits or the contents of files.
