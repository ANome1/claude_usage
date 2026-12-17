//! Logique pure du widget : lecture des fichiers de Claude Code, parsing de l'API
//! des limites, calculs et textes affichés. Aucune dépendance à l'UI ni à Windows,
//! pour pouvoir tout tester avec `cargo test --lib` sur n'importe quel système.
#![forbid(unsafe_code)]

pub mod credentials;
pub mod cron;
pub mod demo;
pub mod format;
pub mod limits;
pub mod local;
pub mod paths;
pub mod schedule;
pub mod tasks;
pub mod transcripts;
