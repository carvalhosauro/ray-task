//! MCP sobre stdio: um objeto JSON-RPC por linha. stdout é exclusivo do protocolo.
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

use super::{ipc, valid_agent, TOOLS};

#[derive(Default)]
struct Options<'a> {
    agent: Option<&'a str>,
    wsl: Option<&'a str>,
}

impl<'a> Options<'a> {
    fn parse(argv: &'a [String]) -> io::Result<Self> {
        let mut opts = Self::default();
        for pair in argv.chunks(2) {
            match pair {
                [flag, name] if flag == "--agent" && opts.agent.is_none() && valid_agent(name) => opts.agent = Some(name),
                [flag, name]
                    if flag == "--wsl"
                        && opts.wsl.is_none()
                        && name.starts_with(char::is_alphanumeric)
                        && name.chars().all(|c| c.is_alphanumeric() || " ._-".contains(c))
                        && !name.ends_with(' ') =>
                {
                    opts.wsl = Some(name)
                }
                _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, "Uso: ray-task mcp [--agent NOME] [--wsl DISTRIBUIÇÃO]")),
            }
        }
        Ok(opts)
    }
}

fn property(key: &str) -> Value {
    match key {
        "id" => json!({"type":"integer","minimum":1}),
        "today" => json!({"type":"boolean"}),
        "limit" => json!({"type":"integer","minimum":1,"maximum":1000}),
        "notes" => json!({"type":"string","description":"Full notes. An empty string clears them."}),
        "due_date" => json!({"type":["string","null"],"description":"Local date YYYY-MM-DD. Null clears the date and time."}),
        "due_time" => json!({"type":["string","null"],"description":"Local time HH:MM. Requires a date. Null clears the time."}),
        "tags" => {
            json!({"type":"array","items":{"type":"string","minLength":1},"description":"Replace project tags by name. Missing tags are created. [] clears tags."})
        }
        "tag_ids" => {
            json!({"type":"array","items":{"type":"integer","minimum":1},"description":"Replace tags with existing IDs from this project. Alternative to tags."})
        }
        "files" => json!({"type":"array","items":{"type":"string","minLength":1}}),
        "repo" => {
            json!({"type":"string","minLength":1,"description":"Absolute path to a local Git working directory. Capture its branch, HEAD and a unique local refs/pull/<number>/head match."})
        }
        "project" => json!({"type":"string","description":"Existing project name or ID."}),
        "status" => json!({"type":"string","enum":["all","open","in_progress","blocked","done"]}),
        "agent" => json!({"type":"string","minLength":1,"maxLength":64,"description":"Stable, distinct agent name for task ownership."}),
        _ => json!({"type":"string","minLength":1}),
    }
}

fn tools() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|(op, description, required, optional)| {
            let properties: Value = required.iter().chain(optional.iter()).map(|key| (key.to_string(), property(key))).collect();
            json!({"name":format!("ray_task_{op}"),"description":description,
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}})
        })
        .collect()
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

#[derive(Default)]
enum State {
    #[default]
    New,
    Negotiated(String),
    Ready(String),
}

impl State {
    fn handle(&mut self, line: &str, opts: &Options) -> Option<Value> {
        let Ok(msg) = serde_json::from_str::<Value>(line) else { return Some(error(&Value::Null, -32700, "Parse error")) };
        let id = &msg["id"];
        if msg["jsonrpc"] != "2.0"
            || !msg["method"].is_string()
            || (msg.get("id").is_some() && !(id.is_string() || id.is_i64() || id.is_u64()))
        {
            return Some(error(&Value::Null, -32600, "Invalid Request"));
        }
        let method = msg["method"].as_str()?;
        let params = &msg["params"];
        if msg.get("id").is_none() {
            if method == "notifications/initialized" {
                if let State::Negotiated(agent) = self {
                    *self = State::Ready(agent.clone());
                }
            }
            return None;
        }
        let result = match method {
            "ping" => json!({}),
            "initialize" if matches!(self, State::New) => {
                let Some(version) = params["protocolVersion"].as_str() else { return Some(error(id, -32602, "Missing protocolVersion")) };
                let version = match version {
                    "2024-11-05" | "2025-03-26" | "2025-06-18" => version,
                    _ => "2025-11-25",
                };
                let env_agent = std::env::var("RAY_TASK_AGENT").ok();
                let agent = opts.agent.or(env_agent.as_deref()).or_else(|| params["clientInfo"]["name"].as_str()).unwrap_or("mcp");
                *self = State::Negotiated(agent.into());
                json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"ray-task","version":env!("CARGO_PKG_VERSION")}})
            }
            _ if !matches!(self, State::Ready(_)) => return Some(error(id, -32600, "Initialize the session first")),
            "tools/list" => json!({"tools":tools()}),
            "tools/call" => {
                let Some(op) =
                    params["name"].as_str().and_then(|n| n.strip_prefix("ray_task_")).filter(|op| TOOLS.iter().any(|t| t.0 == *op))
                else {
                    return Some(error(id, -32602, "Unknown tool"));
                };
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let State::Ready(agent) = self else { unreachable!() };
                match ipc::dispatch(op, args, agent, opts.wsl) {
                    Ok(result) => json!({"content":[{"type":"text","text":result.to_string()}],"structuredContent":result,"isError":false}),
                    Err(e) => json!({"content":[{"type":"text","text":e}],"isError":true}),
                }
            }
            _ => return Some(error(id, -32601, "Method not found")),
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
}

pub fn serve(input: impl BufRead, mut output: impl Write, argv: &[String]) -> io::Result<()> {
    let opts = Options::parse(argv)?;
    let mut state = State::default();
    for line in input.lines() {
        if let Some(response) = state.handle(&line?, &opts) {
            writeln!(output, "{response}")?;
            output.flush()?;
        }
    }
    Ok(())
}
