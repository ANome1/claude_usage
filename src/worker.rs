use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use eframe::egui;
use usage_core::limits::{Limits, LimitsError};
use usage_core::local::LocalSnapshot;

use crate::journal;
use crate::source::{LimitsSource, LocalSource};

/// Les limites bougent vite pendant une session ; l'endpoint limite le débit, d'où 5 min.
const LIMITS_EVERY: Duration = Duration::from_secs(5 * 60);
const LIMITS_FIRST_RETRY: Duration = Duration::from_secs(60);
const LIMITS_MAX_RETRY: Duration = Duration::from_secs(15 * 60);
const RATE_LIMITED_DEFAULT: Duration = Duration::from_secs(10 * 60);
const RATE_LIMITED_MAX: Duration = Duration::from_secs(30 * 60);
/// Lecture locale : seulement les octets ajoutés aux journaux, donc peu coûteuse.
const LOCAL_EVERY: Duration = Duration::from_secs(60);

pub enum Msg {
    Limits(Result<Limits, LimitsError>),
    Local(LocalSnapshot),
}

pub struct Workers {
    pub rx: Receiver<Msg>,
    refresh_limits: Sender<()>,
    refresh_local: Sender<()>,
}

impl Workers {
    pub fn spawn(
        mut limits: Box<dyn LimitsSource>,
        mut local: Box<dyn LocalSource>,
        ctx: egui::Context,
    ) -> Self {
        let (tx, rx) = mpsc::channel();

        let (refresh_limits, limits_rx) = mpsc::channel::<()>();
        let limits_tx = tx.clone();
        let limits_ctx = ctx.clone();
        thread::spawn(move || {
            let mut retry = LIMITS_FIRST_RETRY;
            loop {
                let result = limits.fetch();
                let wait = match &result {
                    Ok(_) => {
                        retry = LIMITS_FIRST_RETRY;
                        LIMITS_EVERY
                    }
                    Err(error) => {
                        journal::error("limites", error.detail());
                        match error {
                            // Rien à gagner à insister : on attend que Claude Code se reconnecte.
                            LimitsError::NotSignedIn | LimitsError::Expired => LIMITS_EVERY,
                            LimitsError::RateLimited(after) => after
                                .map(Duration::from_secs)
                                .unwrap_or(RATE_LIMITED_DEFAULT)
                                .clamp(LIMITS_FIRST_RETRY, RATE_LIMITED_MAX),
                            LimitsError::Network(_) | LimitsError::Api(_) => {
                                let wait = retry;
                                retry = (retry * 2).min(LIMITS_MAX_RETRY);
                                wait
                            }
                        }
                    }
                };
                if limits_tx.send(Msg::Limits(result)).is_err() {
                    break;
                }
                limits_ctx.request_repaint();
                if !wait_or_refresh(&limits_rx, wait) {
                    break;
                }
            }
        });

        let (refresh_local, local_rx) = mpsc::channel::<()>();
        thread::spawn(move || {
            loop {
                if tx.send(Msg::Local(local.read())).is_err() {
                    break;
                }
                ctx.request_repaint();
                if !wait_or_refresh(&local_rx, LOCAL_EVERY) {
                    break;
                }
            }
        });

        Self {
            rx,
            refresh_limits,
            refresh_local,
        }
    }

    pub fn refresh(&self) {
        // Un worker arrêté a déjà signalé sa fin par le canal fermé ; rien d'autre à faire.
        let _ = self.refresh_limits.send(());
        let _ = self.refresh_local.send(());
    }
}

/// Attend `wait` ou une demande de rafraîchissement. Faux si l'UI est fermée.
fn wait_or_refresh(refresh: &Receiver<()>, wait: Duration) -> bool {
    match refresh.recv_timeout(wait) {
        Ok(()) | Err(RecvTimeoutError::Timeout) => true,
        Err(RecvTimeoutError::Disconnected) => false,
    }
}
