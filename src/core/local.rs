//! Tout ce que le widget lit sur le disque, réuni en une photo prête à afficher.

use chrono::{DateTime, Duration, Local, Utc};

use crate::paths::ClaudePaths;
use crate::schedule::{self, ScheduledTask};
use crate::tasks::{self, TaskList};
use crate::transcripts::{TodayCounter, Usage};

/// Une session sans réponse depuis plus longtemps n'est plus « active ».
const ACTIVE_FOR: Duration = Duration::minutes(10);
/// Une liste de tâches pas touchée depuis plus longtemps est considérée abandonnée.
const TASKS_FOR: Duration = Duration::hours(12);

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectTasks {
    /// Dossier de la session, ou `None` si on ne retrouve pas la session.
    pub project: Option<String>,
    pub list: TaskList,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalSnapshot {
    pub today: Usage,
    /// Dossier de la session Claude Code qui a répondu dans les 10 dernières minutes.
    pub active_project: Option<String>,
    pub tasks: Vec<ProjectTasks>,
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
        let sessions = self.counter.sessions();
        let tasks = tasks::load(
            &self.paths.tasks(),
            &self.paths.todos(),
            now_utc - TASKS_FOR,
        )
        .into_iter()
        .map(|list| ProjectTasks {
            project: sessions.get(&list.id).map(|s| s.project.clone()),
            list,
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
            active_project: self
                .counter
                .active_session(now_utc - ACTIVE_FOR)
                .map(|s| s.project.clone()),
            tasks,
            scheduled,
            claude_found,
        }
    }
}
