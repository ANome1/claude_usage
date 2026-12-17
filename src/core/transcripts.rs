//! Consommation du jour, lue dans les journaux de session de Claude Code
//! (`~/.claude/projects/<projet>/<session>.jsonl`, une ligne JSON par événement).

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Local, NaiveDate, Utc};
use serde::Deserialize;

/// Une ligne plus longue que ça est un résultat d'outil énorme, jamais une réponse avec usage.
const MAX_LINE: usize = 4 * 1024 * 1024;
/// `projects/<projet>/<session>/subagents/<agent>.jsonl` est le plus profond connu.
const MAX_DEPTH: usize = 4;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_write: u64,
    pub cache_read: u64,
    /// Réponses de Claude comptées (une par message d'API, même découpé en plusieurs lignes).
    pub replies: u32,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.input
            .saturating_add(self.output)
            .saturating_add(self.cache_write)
            .saturating_add(self.cache_read)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// Nom du dossier de travail de la session (`claude_usage`, pas le chemin complet).
    pub project: String,
    pub last_activity: DateTime<Utc>,
}

/// Compte les tokens du jour en ne relisant que ce qui a été ajouté aux journaux
/// depuis le passage précédent.
#[derive(Debug, Default)]
pub struct TodayCounter {
    day: Option<NaiveDate>,
    read_up_to: HashMap<PathBuf, u64>,
    seen: HashSet<String>,
    usage: Usage,
    sessions: HashMap<String, Session>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<DateTime<Utc>>,
    session_id: Option<String>,
    cwd: Option<String>,
    request_id: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    usage: Option<RawUsage>,
}

#[derive(Deserialize)]
struct RawUsage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
}

impl TodayCounter {
    pub fn usage(&self) -> Usage {
        self.usage
    }

    pub fn sessions(&self) -> &HashMap<String, Session> {
        &self.sessions
    }

    /// La session la plus récemment active, si elle a bougé depuis `since`.
    pub fn active_session(&self, since: DateTime<Utc>) -> Option<&Session> {
        self.sessions
            .values()
            .filter(|session| session.last_activity >= since)
            .max_by_key(|session| session.last_activity)
    }

    /// Lit les journaux modifiés aujourd'hui. Une erreur sur un fichier n'arrête pas les autres ;
    /// seule l'absence du dossier `projects` remonte.
    pub fn scan(&mut self, projects: &Path, now: DateTime<Local>) -> io::Result<()> {
        let today = now.date_naive();
        if self.day != Some(today) {
            *self = Self {
                day: Some(today),
                ..Self::default()
            };
        }
        let day_start = start_of_day(now);
        let mut files = Vec::new();
        collect_journals(projects, 0, SystemTime::from(day_start), &mut files)?;
        for path in files {
            let from = self.read_up_to.get(&path).copied().unwrap_or(0);
            match self.read_from(&path, from, day_start.with_timezone(&Utc)) {
                Ok(to) => {
                    self.read_up_to.insert(path, to);
                }
                Err(_) => continue,
            }
        }
        Ok(())
    }

    fn read_from(&mut self, path: &Path, from: u64, day_start: DateTime<Utc>) -> io::Result<u64> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        // Fichier réécrit plus court : on relit tout, `seen` évite de compter deux fois.
        let mut offset = if len < from { 0 } else { from };
        file.seek(SeekFrom::Start(offset))?;
        let mut reader = BufReader::new(file);
        let mut line = Vec::new();
        loop {
            line.clear();
            let read = reader.read_until(b'\n', &mut line)?;
            // Ligne pas encore terminée : Claude Code est en train de l'écrire.
            if read == 0 || line.last() != Some(&b'\n') {
                break;
            }
            offset += read as u64;
            if read <= MAX_LINE
                && let Ok(text) = std::str::from_utf8(&line)
            {
                self.ingest(text, day_start);
            }
        }
        Ok(offset)
    }

    /// Prend en compte une ligne de journal. Public pour les tests.
    pub fn ingest(&mut self, text: &str, day_start: DateTime<Utc>) {
        if !text.contains("\"assistant\"") {
            return;
        }
        let Ok(line) = serde_json::from_str::<Line>(text) else {
            return;
        };
        if line.kind.as_deref() != Some("assistant") {
            return;
        }
        let Some(at) = line.timestamp else { return };
        if let (Some(id), Some(cwd)) = (&line.session_id, &line.cwd) {
            let entry = self.sessions.entry(id.clone()).or_insert_with(|| Session {
                project: project_name(cwd),
                last_activity: at,
            });
            entry.last_activity = entry.last_activity.max(at);
        }
        if at < day_start {
            return;
        }
        let Some(message) = line.message else { return };
        let Some(usage) = message.usage else { return };
        // Une réponse longue est écrite en plusieurs lignes qui répètent le même usage.
        let key = format!(
            "{}:{}",
            message.id.as_deref().unwrap_or(""),
            line.request_id.as_deref().unwrap_or("")
        );
        if key != ":" && !self.seen.insert(key) {
            return;
        }
        let total = &mut self.usage;
        total.input = total.input.saturating_add(usage.input_tokens.unwrap_or(0));
        total.output = total
            .output
            .saturating_add(usage.output_tokens.unwrap_or(0));
        total.cache_write = total
            .cache_write
            .saturating_add(usage.cache_creation_input_tokens.unwrap_or(0));
        total.cache_read = total
            .cache_read
            .saturating_add(usage.cache_read_input_tokens.unwrap_or(0));
        total.replies = total.replies.saturating_add(1);
    }
}

fn start_of_day(now: DateTime<Local>) -> DateTime<Local> {
    now.date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|midnight| midnight.and_local_timezone(Local).earliest())
        .unwrap_or(now)
}

fn collect_journals(
    dir: &Path,
    depth: usize,
    modified_since: SystemTime,
    out: &mut Vec<PathBuf>,
) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            if depth < MAX_DEPTH {
                let _ = collect_journals(&path, depth + 1, modified_since, out);
            }
        } else if kind.is_file()
            && path.extension().is_some_and(|ext| ext == "jsonl")
            && entry
                .metadata()
                .and_then(|meta| meta.modified())
                .is_ok_and(|modified| modified >= modified_since)
        {
            out.push(path);
        }
    }
    Ok(())
}

/// `C:\Users\moi\Projets\claude_usage` → `claude_usage`.
pub fn project_name(cwd: &str) -> String {
    cwd.trim_end_matches(['\\', '/'])
        .rsplit(['\\', '/'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(cwd)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(raw: &str) -> DateTime<Utc> {
        raw.parse().unwrap()
    }

    fn reply(id: &str, request: &str, at: &str, output: u64) -> String {
        format!(
            r#"{{"type":"assistant","timestamp":"{at}","sessionId":"s1","cwd":"C:\\Users\\anome\\Projets\\claude_usage","requestId":"{request}","message":{{"id":"{id}","model":"claude-opus-5-5","usage":{{"input_tokens":10,"output_tokens":{output},"cache_creation_input_tokens":100,"cache_read_input_tokens":1000}}}}}}"#
        )
    }

    #[test]
    fn sums_every_kind_of_token() {
        let mut counter = TodayCounter::default();
        counter.ingest(
            &reply("msg_1", "req_1", "2026-12-17T09:00:00Z", 50),
            utc("2026-12-17T00:00:00Z"),
        );
        counter.ingest(
            &reply("msg_2", "req_2", "2026-12-17T09:05:00Z", 70),
            utc("2026-12-17T00:00:00Z"),
        );
        let usage = counter.usage();
        assert_eq!(usage.input, 20);
        assert_eq!(usage.output, 120);
        assert_eq!(usage.cache_write, 200);
        assert_eq!(usage.cache_read, 2000);
        assert_eq!(usage.replies, 2);
        assert_eq!(usage.total(), 2340);
    }

    #[test]
    fn repeated_lines_of_one_reply_count_once() {
        let mut counter = TodayCounter::default();
        let line = reply("msg_1", "req_1", "2026-12-17T09:00:00Z", 50);
        counter.ingest(&line, utc("2026-12-17T00:00:00Z"));
        counter.ingest(&line, utc("2026-12-17T00:00:00Z"));
        assert_eq!(counter.usage().replies, 1);
        assert_eq!(counter.usage().output, 50);
    }

    #[test]
    fn yesterday_is_not_counted_but_names_the_session() {
        let mut counter = TodayCounter::default();
        counter.ingest(
            &reply("msg_1", "req_1", "2026-12-16T23:59:00Z", 50),
            utc("2026-12-17T00:00:00Z"),
        );
        assert_eq!(counter.usage(), Usage::default());
        assert_eq!(counter.sessions()["s1"].project, "claude_usage");
    }

    #[test]
    fn user_lines_and_garbage_are_ignored() {
        let mut counter = TodayCounter::default();
        let day = utc("2026-12-17T00:00:00Z");
        counter.ingest(r#"{"type":"user","timestamp":"2026-12-17T09:00:00Z","message":{"content":"assistant"}}"#, day);
        counter.ingest("{ coupé en plein \"assistant\"", day);
        counter.ingest("", day);
        assert_eq!(counter.usage(), Usage::default());
    }

    #[test]
    fn active_session_is_the_latest_one() {
        let mut counter = TodayCounter::default();
        let day = utc("2026-12-17T00:00:00Z");
        counter.ingest(&reply("a", "1", "2026-12-17T09:00:00Z", 1), day);
        let other = reply("b", "2", "2026-12-17T09:30:00Z", 1)
            .replace("\"s1\"", "\"s2\"")
            .replace("claude_usage", "Github_widget");
        counter.ingest(&other, day);
        let active = counter.active_session(utc("2026-12-17T09:20:00Z")).unwrap();
        assert_eq!(active.project, "Github_widget");
        assert!(
            counter
                .active_session(utc("2026-12-17T10:00:00Z"))
                .is_none()
        );
    }

    #[test]
    fn project_name_keeps_the_last_folder() {
        assert_eq!(
            project_name(r"C:\Users\anome\Projet Perso\claude_usage\"),
            "claude_usage"
        );
        assert_eq!(project_name("/home/me/widget"), "widget");
        assert_eq!(project_name("C:"), "C:");
    }

    #[test]
    fn scan_reads_only_new_complete_lines() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("usage-scan-{}", std::process::id()));
        let project = dir.join("C--Users-anome-claude-usage");
        std::fs::create_dir_all(&project).unwrap();
        let path = project.join("s1.jsonl");
        let now = Local::now();
        let at = now.with_timezone(&Utc).to_rfc3339();
        let mut file = File::create(&path).unwrap();
        writeln!(file, "{}", reply("m1", "r1", &at, 5)).unwrap();
        write!(file, "{}", reply("m2", "r2", &at, 7)).unwrap();
        file.flush().unwrap();

        let mut counter = TodayCounter::default();
        counter.scan(&dir, now).unwrap();
        assert_eq!(
            counter.usage().output,
            5,
            "la ligne sans fin de ligne attend"
        );

        writeln!(file).unwrap();
        file.flush().unwrap();
        counter.scan(&dir, now).unwrap();
        assert_eq!(counter.usage().output, 12);
        assert_eq!(counter.usage().replies, 2);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
