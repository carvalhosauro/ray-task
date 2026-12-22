//! Histórico recente, carregado somente com o painel aberto.
use chrono::{DateTime, Local};
use ray_core::{db, writer::WriterHandle};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{Actions, ActivityItem, AppWindow};

pub(crate) fn show(ui: &AppWindow, writer: &WriterHandle, id: i32) {
    let actions = ui.global::<Actions>();
    let task = (id > 0).then_some(i64::from(id));
    let result = writer.command(move |conn| db::history(conn, task, false, 100).map_err(|e| e.to_string()));
    let events = match result {
        Ok(events) => {
            actions.set_activity_error("".into());
            events
        }
        Err(error) => {
            tracing::warn!(%error, "ler histórico");
            actions.set_activity_error("Não foi possível carregar o histórico. Tente novamente.".into());
            Vec::new()
        }
    };
    let title = events.first().map(|e| format!("#{} · {}", e.task_id, e.title)).unwrap_or_default();
    let rows: Vec<_> = events.into_iter().map(|e| item(e, task.is_none())).collect();
    actions.set_activity_title(title.into());
    actions.set_activity_rows(ModelRc::new(VecModel::from(rows)));
    actions.set_activity_id(id);
}

fn item(event: db::Event, all: bool) -> ActivityItem {
    let verb = match event.kind.as_str() {
        "created" => "Criada",
        "completed" => "Concluída",
        "reopened" => "Reaberta",
        "started" => "Em andamento",
        "released" => "Liberada",
        "blocked" => "Bloqueada",
        "unblocked" => "Retomada",
        "deleted" => "Apagada",
        "restored" => "Restaurada",
        "progress" => "Progresso",
        _ => "Atualizada",
    };
    let actor = crate::present::agent_name(&event.agent);
    let time =
        DateTime::parse_from_rfc3339(&event.at).map(|d| d.with_timezone(&Local).format("%d/%m/%Y · %H:%M").to_string()).unwrap_or(event.at);

    let mut refs = vec![];
    if let Some(branch) = event.branch {
        refs.push(format!("Branch {branch}"));
    }
    if let Some(pr) = event.pr {
        refs.push(format!("PR {pr}"));
    }
    if let Some(commit) = event.commit {
        refs.push(format!("Commit {commit}"));
    }
    refs.extend(serde_json::from_str::<Vec<String>>(&event.files_json).unwrap_or_default());
    ActivityItem {
        label: format!("{verb} · {actor}").into(),
        time: time.into(),
        task_id: event.task_id as i32,
        task_title: if all { format!("#{} · {}", event.task_id, event.title).into() } else { Default::default() },
        detail: event.message.unwrap_or_default().into(),
        refs: refs.join("  ·  ").into(),
        alert: event.kind == "blocked",
        done: event.kind == "completed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translated_activity_keeps_title_and_preserves_custom_agent_names() {
        for (kind, actor, label) in [
            ("created", "import", "Criada · Importação"),
            ("released", "claude-code", "Liberada · Claude Code"),
            ("reopened", "desktop", "Reaberta · Você"),
            ("restored", "desktop", "Restaurada · Você"),
            ("updated", "cli", "Atualizada · Terminal"),
            ("deleted", "outro", "Apagada · outro"),
        ] {
            let event = db::Event {
                id: 1,
                task_id: 7,
                title: "Teste".into(),
                kind: kind.into(),
                agent: actor.into(),
                at: "2026-10-05T14:30:00.333Z".into(),
                message: None,
                branch: None,
                pr: None,
                commit: None,
                files_json: "[]".into(),
            };
            let row = item(event, true);
            assert_eq!(row.label, label);
            assert_eq!(row.task_title, "#7 · Teste");
            assert!(row.time.contains("2026 · "));
            assert!(row.refs.is_empty());
        }
    }
}
