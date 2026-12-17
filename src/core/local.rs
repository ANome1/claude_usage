//! Tout ce que le widget lit sur le disque, réuni en une photo prête à afficher.

use chrono::{DateTime, Duration, Local, Utc};

use crate::paths::ClaudePaths;
use crate::schedule::{self, ScheduledTask};
use crate::tasks;
use crate::transcripts::{TodayCounter, Usage};

/// Une session qui a bougé dans cette fenêtre est « en cours ».
const RECENT_FOR: Duration = Duration::hours(2);
/// Une session qui a bougé dans cette fenêtre est en train de travailler.
const LIVE_FOR: Duration = Duration::minutes(5);

#[derive(Debug, Clone, PartialEq)]
pub struct SessionView {
    pub id: String,
    /// Dossier de travail (`claude_usage`), si les journaux le donnent.
    pub project: Option<String>,
    pub title: Option<String>,
    /// Tâche « en cours » de la liste de tâches de la session, s'il y en a une.
    pub current_task: Option<String>,
    pub last_activity: DateTime<Utc>,
    pub today: Usage,
    /// A répondu ou reçu une demande dans les 5 dernières minutes.
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalSnapshot {
    pub today: Usage,
    /// Sessions actives dans les 2 dernières heures, la plus récente d'abord.
    pub sessions: Vec<SessionView>,
    pub scheduled: Vec<ScheduledTask>,
    /// Faux si le dossier `.claude` est introuvable : Claude Code n'est pas installé.
    pub claude_found: bool,
}

pub struct LocalReader {
    paths: ClaudePaths,
    counter: TodayCounter,
}

impl LocalReader {
    pub fn new(paths: ClaudePaths) -> Self {
        Self {
            paths,
            counter: TodayCounter::default(),
        }
    }

    pub fn read(&mut self, now: DateTime<Local>) -> LocalSnapshot {
        let now_utc = now.with_timezone(&Utc);
        let claude_found = self.counter.scan(&self.paths.projects(), now).is_ok();
        let task_lists = tasks::load(
            &self.paths.tasks(),
            &self.paths.todos(),
            now_utc - RECENT_FOR,
        );
        let sessions = self
            .counter
            .recent_sessions(now_utc - RECENT_FOR)
            .into_iter()
            .filter_map(|(id, session)| {
                let last_activity = session.last_activity?;
                let list = task_lists.iter().find(|list| list.id == id);
                Some(SessionView {
                    id: id.to_owned(),
                    project: session.project.clone(),
                    title: session.title.clone(),
                    current_task: list.and_then(|list| list.current.clone()),
                    last_activity,
                    today: session.today,
                    live: now_utc - last_activity <= LIVE_FOR,
                })
            })
            .collect();
        let scheduled = self
            .paths
            .desktop_sessions
            .as_deref()
            .map(|dir| schedule::load(dir, now))
            .unwrap_or_default();
        LocalSnapshot {
            today: self.counter.usage(),
            sessions,
            scheduled,
            claude_found,
        }
    }
}
