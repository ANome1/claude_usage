//! Tâches planifiées locales de l'app desktop de Claude. Leur horaire est rangé dans des
//! fichiers `scheduled-tasks.json` sous `%APPDATA%\Claude\claude-code-sessions\…`.
//! Ce format n'est pas documenté : la lecture accepte un objet seul, un tableau, ou un
//! objet qui contient le tableau, et ignore tout ce qu'elle ne reconnaît pas.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, NaiveDateTime};
use serde_json::Value;

use crate::cron::Cron;

const FILE_NAME: &str = "scheduled-tasks.json";
const MAX_FILE: u64 = 1024 * 1024;
const MAX_DEPTH: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledTask {
    pub name: String,
    pub next_run: DateTime<Local>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub cron: String,
    pub enabled: bool,
}

/// Toutes les entrées planifiées d'un fichier, où qu'elles soient dans le JSON.
pub fn parse(text: &str) -> Vec<Entry> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    collect(&value, &mut out);
    out
}

fn collect(value: &Value, out: &mut Vec<Entry>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| collect(item, out)),
        Value::Object(map) => {
            if let Some(cron) = map.get("cronExpression").and_then(Value::as_str) {
                let name = ["name", "id", "taskName"]
                    .iter()
                    .find_map(|key| map.get(*key).and_then(Value::as_str))
                    .unwrap_or("tâche sans nom");
                out.push(Entry {
                    name: name.to_owned(),
                    cron: cron.to_owned(),
                    enabled: map.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                });
            } else {
                map.values().for_each(|inner| collect(inner, out));
            }
        }
        _ => {}
    }
}

/// Prochains passages des tâches actives, le plus proche d'abord. Une tâche présente
/// dans plusieurs fichiers n'apparaît qu'une fois.
pub fn upcoming(entries: Vec<Entry>, now: NaiveDateTime) -> Vec<ScheduledTask> {
    let mut seen = HashSet::new();
    let mut tasks: Vec<ScheduledTask> = entries
        .into_iter()
        .filter(|entry| entry.enabled && seen.insert(entry.name.clone()))
        .filter_map(|entry| {
            let next = Cron::parse(&entry.cron)?.next_after(now)?;
            let next_run = next.and_local_timezone(Local).earliest()?;
            Some(ScheduledTask {
                name: entry.name,
                next_run,
            })
        })
        .collect();
    tasks.sort_by_key(|task| task.next_run);
    tasks
}

pub fn load(desktop_sessions: &Path, now: DateTime<Local>) -> Vec<ScheduledTask> {
    let mut files = Vec::new();
    find_files(desktop_sessions, 0, &mut files);
    let entries = files
        .iter()
        .filter(|path| std::fs::metadata(path).is_ok_and(|meta| meta.len() <= MAX_FILE))
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .flat_map(|text| parse(&text))
        .collect();
    upcoming(entries, now.naive_local())
}

fn find_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() && depth < MAX_DEPTH => find_files(&path, depth + 1, out),
            Ok(kind) if kind.is_file() && entry.file_name() == FILE_NAME => out.push(path),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> NaiveDateTime {
        NaiveDateTime::parse_from_str("2026-12-17 18:16", "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn reads_the_documented_single_object() {
        let entries = parse(
            r#"{"id":"my-task","cronExpression":"*/30 9-20 * * 1-5","enabled":true,"model":"claude-sonnet-4-6","cwd":"/p","permissionMode":"acceptEdits","approvedPermissions":[{"toolName":"Bash"}]}"#,
        );
        assert_eq!(
            entries,
            vec![Entry {
                name: "my-task".into(),
                cron: "*/30 9-20 * * 1-5".into(),
                enabled: true
            }]
        );
    }

    #[test]
    fn reads_arrays_and_wrapped_lists() {
        assert_eq!(parse(r#"[{"id":"a","cronExpression":"0 9 * * *"},{"id":"b","cronExpression":"0 * * * *"}]"#).len(), 2);
        assert_eq!(
            parse(r#"{"scheduledTasks":[{"id":"a","cronExpression":"0 9 * * *"}]}"#).len(),
            1
        );
        assert!(parse(r#"{"other":1}"#).is_empty());
        assert!(parse("cassé").is_empty());
    }

    #[test]
    fn upcoming_skips_paused_and_sorts_by_time() {
        let entries = vec![
            Entry {
                name: "revue-du-matin".into(),
                cron: "0 9 * * *".into(),
                enabled: true,
            },
            Entry {
                name: "en-pause".into(),
                cron: "* * * * *".into(),
                enabled: false,
            },
            Entry {
                name: "chaque-heure".into(),
                cron: "0 * * * *".into(),
                enabled: true,
            },
            Entry {
                name: "cron-invalide".into(),
                cron: "99 * * * *".into(),
                enabled: true,
            },
        ];
        let tasks = upcoming(entries, now());
        let names: Vec<_> = tasks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["chaque-heure", "revue-du-matin"]);
        assert_eq!(tasks[0].next_run.format("%d %H:%M").to_string(), "17 19:00");
    }

    #[test]
    fn duplicates_across_files_appear_once() {
        let entry = Entry {
            name: "x".into(),
            cron: "0 9 * * *".into(),
            enabled: true,
        };
        assert_eq!(upcoming(vec![entry.clone(), entry], now()).len(), 1);
    }
}
