use std::io::{self, Write};

use serde_json::{json, Value};

use super::{ipc, mcp, Result};

const HELP: &str = "ray-task — sem argumentos abre o aplicativo

  ray-task projects
  ray-task list [--project NOME_OU_ID] [--status open|in_progress|done|all]
  ray-task get ID
  ray-task add TÍTULO [--project NOME_OU_ID]
  ray-task start|release|complete|reopen ID
  ray-task log ID MENSAGEM [--commit REF] [--file CAMINHO]...
  ray-task history [ID] [--today] [--limit 1..1000]
  ray-task mcp

Use --json para saída estruturada e --agent NOME ou RAY_TASK_AGENT para identificar quem alterou a tarefa.";

pub fn run(mut argv: Vec<String>) -> i32 {
    let mut json = false;
    let mut literal = false;
    argv.retain(|arg| {
        literal |= arg == "--";
        if !literal && arg == "--json" {
            json = true;
            return false;
        }
        true
    });
    match argv.first().map(String::as_str) {
        Some("--help" | "-h" | "help") => {
            println!("{HELP}");
            return 0;
        }
        Some("--version" | "-V") => {
            println!("ray-task {}", env!("CARGO_PKG_VERSION"));
            return 0;
        }
        Some("mcp") if argv.len() == 1 => {
            return match mcp::serve(io::stdin().lock(), io::stdout().lock()) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        _ => {}
    }
    let details = argv.first().is_some_and(|s| s == "get");
    match parse(argv).and_then(|(op, args)| ipc::dispatch(&op, args, "cli")) {
        Ok(value) => {
            let mut out = if json { value.to_string() } else { human(&value) };
            if details && !json {
                if let Some(date) = value["due_date"].as_str() {
                    out.push_str(&format!("\nPrazo: {date}"));
                    if let Some(time) = value["due_time"].as_str() {
                        out.push_str(&format!(" {time}"));
                    }
                }
                if let Some(notes) = value["notes"].as_str().filter(|s| !s.is_empty()) {
                    out.push_str(&format!("\n{notes}"));
                }
            }
            if writeln!(io::stdout().lock(), "{out}").is_err() {
                return 1;
            }
            0
        }
        Err(error) => {
            if json {
                eprintln!("{}", json!({"error":error}));
            } else {
                eprintln!("ray-task: {error}\nUse ray-task --help.");
            }
            1
        }
    }
}

fn parse(argv: Vec<String>) -> Result<(String, Value)> {
    let mut iter = argv.into_iter();
    let op = iter.next().ok_or("Falta o comando.")?;
    let mut positionals = vec![];
    let mut args = json!({});
    while let Some(arg) = iter.next() {
        if arg == "--" {
            positionals.extend(iter);
            break;
        }
        let Some(flag) = arg.strip_prefix("--") else {
            positionals.push(arg);
            continue;
        };
        if args.get(flag).is_some() {
            return Err(format!("Opção repetida: {arg}"));
        }
        if flag == "today" {
            args["today"] = json!(true);
            continue;
        }
        let value = iter.next().filter(|s| !s.starts_with("--")).ok_or_else(|| format!("Falta o valor de {arg}."))?;
        match flag {
            "limit" => args["limit"] = json!(value.parse::<i64>().map_err(|_| "Limite inválido.")?),
            "file" => {
                if args.get("files").is_none() {
                    args["files"] = json!([]);
                }
                args["files"].as_array_mut().unwrap().push(json!(value));
            }
            "agent" | "commit" | "project" | "status" => args[flag] = json!(value),
            _ => return Err(format!("Opção desconhecida: {arg}")),
        }
    }
    let mut words = positionals.into_iter();
    if op == "add" {
        args["title"] = json!(words.next().ok_or("Falta o título.")?);
    } else if let Some(id) = words.next() {
        args["id"] = json!(id.parse::<i64>().map_err(|_| "ID inválido.")?);
        if op == "log" {
            args["message"] = json!(words.next().ok_or("Falta a mensagem.")?);
        }
    }
    if words.next().is_some() {
        return Err("Argumentos demais. Use aspas para textos com espaços.".into());
    }
    Ok((op, args))
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn human(v: &Value) -> String {
    for key in ["tasks", "projects", "events"] {
        if let Some(rows) = v[key].as_array() {
            return rows.iter().map(human).collect::<Vec<_>>().join("\n");
        }
    }
    if v.get("kind").is_some() {
        let mut line = format!(
            "{}  #{}  {}  {}  {}  {}",
            text(&v["at"]),
            v["task_id"],
            text(&v["kind"]),
            text(&v["agent"]),
            text(&v["title"]),
            text(&v["message"])
        );
        if let Some(commit) = v["commit"].as_str() {
            line.push_str(&format!("  {commit}"));
        }
        if let Some(files) = v["files"].as_array() {
            for file in files {
                line.push_str(&format!("  {}", text(file)));
            }
        }
        return line.trim().to_string();
    }
    if let Some(name) = v["name"].as_str() {
        return format!("#{}  {name}", v["id"]);
    }
    let mut line = format!("#{}  {}  {}", v["id"], text(&v["status"]), text(&v["title"]));
    if let Some(project) = v["project"].as_str() {
        line.push_str(&format!("  [{project}]"));
    }
    if let Some(owner) = v["claimed_by"].as_str() {
        line.push_str(&format!("  @{owner}"));
    }
    line
}
