//! Listes de tâches des sessions Claude Code :
//! - `~/.claude/tasks/<liste>/<n>.json` : un fichier par tâche (outil Task, versions récentes) ;
//! - `~/.claude/todos/<session>-agent-<agent>.json` : un tableau par session (TodoWrite, anciennes versions).

use std::path::Path;
use std::time::SystemTime;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;

/// Plafond par fichier : une liste de tâches réaliste pèse quelques Ko.
const MAX_FILE: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pending,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub title: String,
    /// Forme « en cours » du titre (« Écriture du parseur »), si Claude l'a donnée.
    pub active_title: Option<String>,
    pub status: Status,
}

/// Une liste de tâches pas encore terminée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskList {
    /// Identifiant de la liste : en général l'identifiant de la session.
    pub id: String,
    pub done: usize,
    pub total: usize,
    pub current: Option<String>,
    pub next: Option<String>,
    pub updated: DateTime<Utc>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTask {
    subject: Option<String>,
    content: Option<String>,
    active_form: Option<String>,
    status: Option<String>,
}

impl RawTask {
    fn into_task(self) -> Option<Task> {
        let status = match self.status.as_deref()? {
            "pending" => Status::Pending,
            "in_progress" => Status::InProgress,
            "completed" => Status::Completed,
            _ => return None,
        };
        let title = self.subject.or(self.content)?.trim().to_owned();
        if title.is_empty() {
            return None;
        }
        Some(Task {
            title,
            active_title: self.active_form.filter(|text| !text.trim().is_empty()),
            status,
        })
    }
}

/// Lit un fichier de tâches sous l'une des trois formes connues : une tâche seule,
/// un tableau de tâches, ou un objet `{ "tasks": [...] }`.
pub fn parse(text: &str) -> Vec<Task> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let raw: Vec<Value> = match value {
        Value::Array(items) => items,
        Value::Object(mut map) => match map.remove("tasks") {
            Some(Value::Array(items)) => items,
            _ => vec![Value::Object(map)],
        },
        _ => Vec::new(),
    };
    raw.into_iter()
        .filter_map(|item| serde_json::from_value::<RawTask>(item).ok())
        .filter_map(RawTask::into_task)
        .collect()
}

/// Résume une liste ; `None` si elle est vide ou entièrement terminée.
pub fn summarize(id: String, tasks: &[Task], updated: DateTime<Utc>) -> Option<TaskList> {
    let total = tasks.len();
    let done = tasks
        .iter()
        .filter(|t| t.status == Status::Completed)
        .count();
    if total == 0 || done == total {
        return None;
    }
    let current = tasks
        .iter()
        .find(|t| t.status == Status::InProgress)
        .map(|t| t.active_title.clone().unwrap_or_else(|| t.title.clone()));
    let next = tasks
        .iter()
        .find(|t| t.status == Status::Pending)
        .map(|t| t.title.clone());
    Some(TaskList {
        id,
        done,
        total,
        current,
        next,
        updated,
    })
}

/// Listes non terminées modifiées depuis `since`, la plus récente d'abord.
pub fn load(tasks_dir: &Path, todos_dir: &Path, since: DateTime<Utc>) -> Vec<TaskList> {
    let mut lists = Vec::new();
    for (path, updated) in recent_entries(tasks_dir, since) {
        let id = file_stem(&path);
        let tasks = if path.is_dir() {
            recent_entries(&path, DateTime::<Utc>::MIN_UTC)
                .into_iter()
                .flat_map(|(file, _)| read_small(&file).map(|t| parse(&t)).unwrap_or_default())
                .collect()
        } else {
            read_small(&path).map(|t| parse(&t)).unwrap_or_default()
        };
        lists.extend(summarize(id, &tasks, updated));
    }
    for (path, updated) in recent_entries(todos_dir, since) {
        let stem = file_stem(&path);
        let id = stem.split("-agent-").next().unwrap_or(&stem).to_owned();
        let tasks = read_small(&path).map(|t| parse(&t)).unwrap_or_default();
        lists.extend(summarize(id, &tasks, updated));
    }
    lists.sort_by_key(|list| std::cmp::Reverse(list.updated));
    // Une même session peut apparaître dans les deux dossiers : on garde la plus récente.
    let mut seen = std::collections::HashSet::new();
    lists.retain(|list| seen.insert(list.id.clone()));
    lists
}

fn recent_entries(dir: &Path, since: DateTime<Utc>) -> Vec<(std::path::PathBuf, DateTime<Utc>)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let meta = entry.metadata().ok()?;
            let is_json = path.extension().is_some_and(|ext| ext == "json");
            if !(meta.is_dir() || is_json) {
                return None;
            }
            let modified: DateTime<Utc> = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH).into();
            (modified >= since).then_some((path, modified))
        })
        .collect()
}

fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_FILE {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        "2026-12-17T17:00:00Z".parse().unwrap()
    }

    #[test]
    fn reads_a_single_task_file() {
        let tasks = parse(
            r#"{"id":"3","subject":"Écrire le parseur","description":"…","activeForm":"Écriture du parseur","status":"in_progress","blocks":[],"blockedBy":["2"]}"#,
        );
        assert_eq!(
            tasks,
            vec![Task {
                title: "Écrire le parseur".into(),
                active_title: Some("Écriture du parseur".into()),
                status: Status::InProgress,
            }]
        );
    }

    #[test]
    fn reads_a_todo_array_and_a_tasks_object() {
        let todos = parse(
            r#"[{"content":"Lire les notes","status":"completed","activeForm":"Lecture"},
                {"content":"Coder","status":"pending","activeForm":"Codage"}]"#,
        );
        assert_eq!(todos.len(), 2);
        let wrapped = parse(r#"{"tasks":[{"subject":"A","status":"pending"}]}"#);
        assert_eq!(wrapped[0].title, "A");
    }

    #[test]
    fn unknown_status_and_empty_titles_are_dropped() {
        let tasks = parse(
            r#"[{"content":"x","status":"deleted"},{"content":"  ","status":"pending"},{"status":"pending"}]"#,
        );
        assert!(tasks.is_empty());
        assert!(parse("pas du json").is_empty());
    }

    #[test]
    fn summary_shows_progress_current_and_next() {
        let tasks = parse(
            r#"[{"content":"Lire","status":"completed"},
                {"content":"Coder","status":"in_progress","activeForm":"Codage du widget"},
                {"content":"Tester","status":"pending"},
                {"content":"Publier","status":"pending"}]"#,
        );
        let list = summarize("s1".into(), &tasks, now()).unwrap();
        assert_eq!((list.done, list.total), (1, 4));
        assert_eq!(list.current.as_deref(), Some("Codage du widget"));
        assert_eq!(list.next.as_deref(), Some("Tester"));
    }

    #[test]
    fn finished_or_empty_lists_are_hidden() {
        let done = parse(r#"[{"content":"Lire","status":"completed"}]"#);
        assert!(summarize("s".into(), &done, now()).is_none());
        assert!(summarize("s".into(), &[], now()).is_none());
    }
}
