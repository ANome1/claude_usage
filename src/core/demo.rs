//! Données factices pour le mode démo (`CLAUDE_USAGE_DEMO=1`) : aucun fichier lu,
//! aucune requête envoyée. Sert aussi aux captures d'écran.

use chrono::{DateTime, Duration, Local, Utc};

use crate::limits::{Limits, Window};
use crate::local::{LocalSnapshot, SessionView};
use crate::schedule::ScheduledTask;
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
        sessions: vec![
            SessionView {
                id: "demo-1".into(),
                project: Some("claude_usage".into()),
                title: Some("Widget de consommation Claude".into()),
                current_task: Some("Dessin des barres de limite".into()),
                last_activity: updated - Duration::minutes(1),
                today: Usage {
                    output: 140_000,
                    cache_read: 9_800_000,
                    replies: 88,
                    ..Usage::default()
                },
                live: true,
            },
            SessionView {
                id: "demo-2".into(),
                project: Some("Github_widget".into()),
                title: Some("Mettre à jour le README".into()),
                current_task: None,
                last_activity: updated - Duration::minutes(37),
                today: Usage {
                    output: 41_000,
                    cache_read: 2_300_000,
                    replies: 21,
                    ..Usage::default()
                },
                live: false,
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
