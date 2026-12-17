//! Données factices pour le mode démo (`CLAUDE_USAGE_DEMO=1`) : aucun fichier lu,
//! aucune requête envoyée. Sert aussi aux captures d'écran.

use chrono::{DateTime, Duration, Local, Utc};

use crate::limits::{Limits, Window};
use crate::local::{LocalSnapshot, ProjectTasks};
use crate::schedule::ScheduledTask;
use crate::tasks::TaskList;
use crate::transcripts::Usage;

pub fn limits(now: DateTime<Utc>) -> Limits {
    Limits {
        session: Some(Window {
            used_percent: 62.0,
            resets_at: Some(now + Duration::minutes(84)),
        }),
        week: Some(Window {
            used_percent: 27.0,
            resets_at: Some(now + Duration::days(4) + Duration::hours(15)),
        }),
        per_model: Vec::new(),
    }
}

pub fn local(now: DateTime<Local>) -> LocalSnapshot {
    let updated = now.with_timezone(&Utc);
    LocalSnapshot {
        today: Usage {
            input: 48_200,
            output: 212_700,
            cache_write: 1_350_000,
            cache_read: 17_900_000,
            replies: 143,
        },
        active_project: Some("claude_usage".into()),
        tasks: vec![
            ProjectTasks {
                project: Some("claude_usage".into()),
                list: TaskList {
                    id: "demo-1".into(),
                    done: 3,
                    total: 7,
                    current: Some("Dessin des barres de limite".into()),
                    next: Some("Lecture des tâches planifiées".into()),
                    updated,
                },
            },
            ProjectTasks {
                project: Some("Github_widget".into()),
                list: TaskList {
                    id: "demo-2".into(),
                    done: 1,
                    total: 2,
                    current: None,
                    next: Some("Mettre à jour le README".into()),
                    updated,
                },
            },
        ],
        scheduled: vec![
            ScheduledTask {
                name: "revue-des-pr".into(),
                next_run: now + Duration::minutes(44),
            },
            ScheduledTask {
                name: "audit-dependances".into(),
                next_run: now + Duration::hours(15),
            },
        ],
        claude_found: true,
    }
}
