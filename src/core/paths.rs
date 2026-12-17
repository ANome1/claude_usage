use std::path::PathBuf;

/// Emplacements des fichiers de Claude lus par le widget. Tout est en lecture seule :
/// le widget n'écrit jamais dans ces dossiers.
#[derive(Debug, Clone)]
pub struct ClaudePaths {
    /// `%USERPROFILE%\.claude`, ou `CLAUDE_CONFIG_DIR` si la variable est définie.
    pub config: PathBuf,
    /// `%APPDATA%\Claude\claude-code-sessions` : tâches planifiées de l'app desktop.
    pub desktop_sessions: Option<PathBuf>,
}

impl ClaudePaths {
    pub fn from_env() -> Option<Self> {
        let config = match std::env::var_os("CLAUDE_CONFIG_DIR") {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir),
            _ => {
                let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
                PathBuf::from(home).join(".claude")
            }
        };
        let desktop_sessions = std::env::var_os("APPDATA").map(|appdata| {
            PathBuf::from(appdata)
                .join("Claude")
                .join("claude-code-sessions")
        });
        Some(Self {
            config,
            desktop_sessions,
        })
    }

    pub fn credentials(&self) -> PathBuf {
        self.config.join(".credentials.json")
    }

    pub fn projects(&self) -> PathBuf {
        self.config.join("projects")
    }

    pub fn tasks(&self) -> PathBuf {
        self.config.join("tasks")
    }

    pub fn todos(&self) -> PathBuf {
        self.config.join("todos")
    }

    pub fn scheduled_tasks(&self) -> PathBuf {
        self.config.join("scheduled-tasks")
    }
}
