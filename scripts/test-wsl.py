#!/usr/bin/env python3
"""Run from WSL2 against a downloaded Windows build, using disposable data."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def run(*args, **kwargs):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE, timeout=30, **kwargs).stdout


def windows_var(name):
    # cmd's Unicode output also covers Windows accounts with non-ASCII names.
    output = run("cmd.exe", "/d", "/u", "/c", "set", name).decode("utf-16-le")
    return next(line.partition("=")[2] for line in output.splitlines() if line.startswith(name + "="))


def call(agent, tool, **arguments):
    requests = [
        {"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18",
         "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}},
        {"method": "notifications/initialized"},
        {"id": 2, "method": "tools/call", "params": {"name": "ray_task_" + tool, "arguments": arguments}},
    ]
    data = "".join(json.dumps(dict(req, jsonrpc="2.0")) + "\n" for req in requests)
    out = run(exe, "mcp", "--wsl", distro, "--agent", agent, input=data.encode())
    init, reply = map(json.loads, out.splitlines())
    if init.get("id") != 1 or reply.get("id") != 2 or reply.get("result", {}).get("isError") is not False:
        raise RuntimeError((init, reply))
    return reply["result"]["structuredContent"]


distro = os.environ.get("WSL_DISTRO_NAME")
exe = sys.argv[1] if len(sys.argv) > 1 else shutil.which("ray-task.exe") or "/mnt/c/Program Files/ray-task/bin/ray-task.exe"
if not distro or not exe.lower().endswith(".exe") or not Path(exe).is_file():
    sys.exit("Run from WSL2 with the path to ray-task.exe as the first argument.")
if b"--wsl" not in run(exe, "--help"):
    sys.exit("This Windows build does not support mcp --wsl.")
temp = run("wslpath", "-u", windows_var("TEMP")).decode().strip()
with tempfile.TemporaryDirectory(dir=temp) as data, tempfile.TemporaryDirectory(prefix="ray git ", dir="/tmp") as repo:
    os.environ["RAY_TASK_DATA_DIR"] = run("wslpath", "-w", data).decode().strip()
    os.environ["WSLENV"] = "RAY_TASK_DATA_DIR/w"
    if windows_var("RAY_TASK_DATA_DIR") != os.environ["RAY_TASK_DATA_DIR"]:
        sys.exit("Windows did not receive the isolated data directory.")
    # Require proof of isolation before sending any mutation.
    if json.loads(run(exe, "list", "--json"))["tasks"] or not Path(data, "ray-task.db").is_file():
        sys.exit("Could not verify the temporary database.")
    run("git", "init", "-q", "-b", "feat/wsl", repo)
    run("git", "-C", repo, "-c", "user.name=Test", "-c", "user.email=test@example.org",
        "-c", "core.hooksPath=/dev/null", "commit", "--allow-empty", "--no-gpg-sign", "-qm", "Test")
    sha = run("git", "-C", repo, "rev-parse", "HEAD").decode().strip()
    task = call("codex", "add", title="Revisão WSL")
    task_id = task["id"]
    call("codex", "start", id=task_id)
    call("codex", "log", id=task_id, message="Git OK", repo=repo)
    context = call("claude-code", "context", id=task_id)
    event = context["events"][0]
    if (context["task"]["claimed_by"], event["branch"], event["commit"]) != ("codex", "feat/wsl", sha):
        raise RuntimeError(context)
    call("codex", "complete", id=task_id)
    if json.loads(run(exe, "get", str(task_id), "--json"))["status"] != "done":
        sys.exit("The Windows CLI did not see the completed task.")
print("OK: MCP, shared Windows database, WSL Git, task completion")
