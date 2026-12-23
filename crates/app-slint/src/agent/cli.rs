use std::io::{self, Write};

use serde_json::{json, Value};

use super::{ipc, mcp, Result};

const HELP: &str = "ray-task — sem argumentos abre o aplicativo

  ray-task --palette     Abre a paleta compacta para um atalho do sistema
  ray-task projects
  ray-task create-project NOME
  ray-task list [--project NOME_OU_ID] [--status open|in_progress|blocked|done|all]
  ray-task get ID
  ray-task context ID [--limit 1..1000]
  ray-task add TÍTULO [--project NOME_OU_ID] [detalhes]
  ray-task update ID [--title TÍTULO] [detalhes]
    detalhes: [--notes TEXTO] [--due-date AAAA-MM-DD] [--due-time HH:MM] [--tag NOME]...
    Use --clear-tags para retirar as tags e um texto vazio para remover notas, data ou hora.
  ray-task start|release|complete|reopen ID
  ray-task block ID MOTIVO
  ray-task unblock ID
  ray-task log ID MENSAGEM [--git | --repo DIRETÓRIO] [--branch NOME] [--pr REF] [--commit REF] [--file CAMINHO]...
  ray-task history [ID] [--today] [--limit 1..1000]
  ray-task mcp [--agent NOME] [--wsl DISTRIBUIÇÃO]

Use --wsl no executável do Windows para consultar repositórios Git na distribuição do agente.
Use --git para capturar a branch, o commit e o PR local do diretório atual.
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
            let channel = if cfg!(feature = "preview") { " (preview)" } else { "" };
            println!("ray-task {}{channel}", env!("CARGO_PKG_VERSION"));
            return 0;
        }
        Some("mcp") => {
            return match mcp::serve(io::stdin().lock(), io::stdout().lock(), &argv[1..]) {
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
    match parse(argv)
        .and_then(|(op, args)| ipc::dispatch(&op, args, &std::env::var("RAY_TASK_AGENT").unwrap_or_else(|_| "cli".into()), None))
    {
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
        let key = match flag {
            "due-date" => "due_date",
            "due-time" => "due_time",
            "clear-tags" => "tags",
            _ => flag,
        };
        if args.get(key).is_some() || (flag == "git" && args.get("repo").is_some()) {
            return Err(format!("Opção repetida: {arg}"));
        }
        if flag == "clear-tags" {
            args["tags"] = json!([]);
            continue;
        }
        if flag == "today" {
            args["today"] = json!(true);
            continue;
        }
        let value = if flag == "git" {
            ".".to_string()
        } else {
            iter.next().filter(|s| !s.starts_with("--")).ok_or_else(|| format!("Falta o valor de {arg}."))?
        };
        match flag {
            "git" | "repo" => {
                if value.trim().is_empty() {
                    return Err("Informe o diretório do repositório.".into());
                }
                let path = std::env::current_dir().map_err(|e| e.to_string())?.join(value);
                args["repo"] = json!(path.to_str().ok_or("Caminho inválido.")?);
            }
            "limit" => args["limit"] = json!(value.parse::<i64>().map_err(|_| "Limite inválido.")?),
            "file" | "tag" => {
                let list = if flag == "tag" { "tags" } else { "files" };
                if args.get(list).is_none() {
                    args[list] = json!([]);
                } else if list == "tags" && args[list] == json!([]) {
                    return Err("Use --tag ou --clear-tags.".into());
                }
                args[list].as_array_mut().unwrap().push(json!(value));
            }
            "due-date" | "due-time" => args[key] = if value.is_empty() { Value::Null } else { json!(value) },
            "title" if op == "update" => args[key] = json!(value),
            "notes" => args[key] = json!(value),
            "agent" | "branch" | "pr" | "commit" | "project" | "status" => args[flag] = json!(value),
            _ => return Err(format!("Opção desconhecida: {arg}")),
        }
    }
    let mut words = positionals.into_iter();
    let op = if op == "create-project" { "create_project".to_owned() } else { op };
    if op == "create_project" {
        args["name"] = json!(words.next().ok_or("Falta o nome do projeto.")?);
    } else if op == "add" {
        args["title"] = json!(words.next().ok_or("Falta o título.")?);
    } else if let Some(id) = words.next() {
        args["id"] = json!(id.parse::<i64>().map_err(|_| "ID inválido.")?);
        if op == "block" {
            args["reason"] = json!(words.next().ok_or("Falta o motivo.")?);
        } else if op == "log" {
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
    if let Some(task) = v.get("task") {
        let notes = text(&task["notes"]);
        return format!("{}\n{}\n{}", human(task), notes, human(&json!({"events":v["events"]})));
    }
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
        for key in ["branch", "pr", "commit"] {
            if let Some(value) = v[key].as_str() {
                line.push_str(&format!("  {value}"));
            }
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
    if let Some(agent) = v["completed_by"].as_str() {
        line.push_str(&format!("  concluída por @{agent}"));
    }
    if let Some(reason) = v["blocked_reason"].as_str() {
        line.push_str(&format!("  {reason}"));
    }
    line
}
