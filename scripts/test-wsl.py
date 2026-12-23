#!/usr/bin/env python3
"""Run from WSL2 against a downloaded Windows build, using disposable data."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def run(*args, **kwargs):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE, timeout=30, **kwargs).stdout


def windows_var(name, env=None):
    # cmd's Unicode output also covers Windows accounts with non-ASCII names.
    output = run("cmd.exe", "/d", "/u", "/c", "set", name, env=env).decode("utf-16-le")
    return next(line.partition("=")[2] for line in output.splitlines() if line.upper().startswith(name + "="))


def call(agent, tool, **arguments):
    requests = [
        {"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18",
         "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}},
        {"method": "notifications/initialized"},
        {"id": 2, "method": "tools/call", "params": {"name": "ray_task_" + tool, "arguments": arguments}},
    ]
    data = "".join(json.dumps(dict(req, jsonrpc="2.0")) + "\n" for req in requests)
    out = run(exe, "mcp", "--wsl", distro, "--agent", agent, input=data.encode(), env=test_env)
    init, reply = map(json.loads, out.splitlines())
    if init.get("id") != 1 or reply.get("id") != 2 or reply.get("result", {}).get("isError") is not False:
        raise RuntimeError(f"{tool} falhou: {reply.get('error') or reply.get('result', {}).get('content')}")
    return reply["result"]["structuredContent"]


def setup(choice, name):
    clients = ["codex", "claude"] if choice == "both" else [choice]
    pending = []
    for client in clients:
        if not shutil.which(client):
            sys.exit(f"{client} não encontrado nesta distribuição.")
        check = subprocess.run([client, "mcp", "get", name], capture_output=True, timeout=30)
        if check.returncode == 0:
            print(f"{client} já tem um registro {name}. Mantido sem alterações. Confira com {client} mcp get {name}.")
            continue
        # Never treat an unreadable config or a failed client as an empty registration.
        if b"No MCP server named" not in check.stdout + check.stderr:
            sys.exit(f"Não foi possível conferir {client}. Execute {client} mcp get {name}.")
        pending.append(client)
    for client in pending:
        args = [client, "mcp", "add"]
        if client == "claude":
            args += ["--scope", "user", "--transport", "stdio"]
        agent = "codex" if client == "codex" else "claude-code"
        run(*args, name, "--", exe, "mcp", "--wsl", distro, "--agent", agent)
        print(f"{client} configurado com {name}. Abra uma nova sessão.")


parser = argparse.ArgumentParser(description="Teste o ray-task do Windows na distribuição WSL2 dos agentes.")
parser.add_argument("exe", nargs="?", help="Caminho do ray-task.exe no WSL")
parser.add_argument("--setup", choices=["codex", "claude", "both"], help="Registrar o MCP após o teste")
options = parser.parse_args()
distro = os.environ.get("WSL_DISTRO_NAME")
sibling = Path(__file__).resolve().with_name("ray-task.exe")
default = sibling if sibling.is_file() else shutil.which("ray-task.exe") or "/mnt/c/Program Files/ray-task/bin/ray-task.exe"
exe = str(Path(options.exe or default).absolute())
if not distro or not exe.lower().endswith(".exe") or not Path(exe).is_file():
    sys.exit("Execute dentro do WSL2 com o caminho do ray-task.exe ao lado deste script ou como primeiro argumento.")
if options.setup and any(item.split("/")[0].upper() == "RAY_TASK_DATA_DIR" for item in os.getenv("WSLENV", "").split(":")):
    sys.exit("Remova RAY_TASK_DATA_DIR de WSLENV antes de registrar os clientes.")
if b"--wsl" not in run(exe, "--help"):
    sys.exit("Este executável não oferece mcp --wsl. Confira a versão do ray-task.")
name = "ray-task-preview" if b"(preview)" in run(exe, "--version") else "ray-task"
print(f"Testando {name} em {distro} com banco temporário...", flush=True)
temp = run("wslpath", "-u", windows_var("TEMP")).decode().strip()
with tempfile.TemporaryDirectory(dir=temp) as data, tempfile.TemporaryDirectory(prefix="ray git ", dir="/tmp") as repo:
    windows_data = run("wslpath", "-w", data).decode().strip()
    test_env = dict(os.environ, RAY_TASK_DATA_DIR=windows_data, WSLENV="RAY_TASK_DATA_DIR/w")
    if windows_var("RAY_TASK_DATA_DIR", env=test_env) != windows_data:
        sys.exit("Windows did not receive the isolated data directory.")
    # Require proof of isolation before sending any mutation.
    if json.loads(run(exe, "list", "--json", env=test_env))["tasks"] or not Path(data, "ray-task.db").is_file():
        sys.exit("Could not verify the temporary database.")
    run("git", "init", "-q", "-b", "feat/wsl", repo)
    run("git", "-C", repo, "-c", "user.name=Test", "-c", "user.email=test@example.org",
        "-c", "core.hooksPath=/dev/null", "commit", "--allow-empty", "--no-gpg-sign", "-qm", "Test")
    sha = run("git", "-C", repo, "rev-parse", "HEAD").decode().strip()
    project = call("codex", "create_project", name="Teste WSL")
    task = call("codex", "add", title="Revisão WSL", project=str(project["id"]))
    task_id = task["id"]
    call("codex", "start", id=task_id)
    call("codex", "update", id=task_id, notes="Em revisão", tags=["WSL"], due_date="2028-02-29", due_time="09:00")
    logged = call("codex", "log", id=task_id, message="Git OK", repo=repo)
    context = call("claude-code", "context", id=task_id)
    event = context["events"][0]
    expected = {"claimed_by": "codex", "project": "Teste WSL", "tags": ["WSL"], "notes": "Em revisão",
                "due_date": "2028-02-29", "due_time": "09:00"}
    if any(context["task"].get(key) != value for key, value in expected.items()):
        raise RuntimeError(context)
    if not logged.get("id") or not logged.get("at") or event != logged or (event["branch"], event["commit"]) != ("feat/wsl", sha):
        raise RuntimeError(context)
    call("codex", "complete", id=task_id)
    completed = json.loads(run(exe, "get", str(task_id), "--json", env=test_env))
    if completed["status"] != "done" or completed["completed_by"] != "codex":
        sys.exit("The Windows CLI did not see the completed task.")
print("OK! MCP, banco compartilhado, projetos, edição, Git do WSL e autoria da conclusão verificados.")
if options.setup:
    setup(options.setup, name)
