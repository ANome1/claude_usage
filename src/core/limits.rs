use std::fmt;

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

/// Une fenêtre de limite d'abonnement : part consommée et heure de remise à zéro.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// 0 à 100 ; peut dépasser 100 quand le crédit supplémentaire est utilisé.
    pub used_percent: f32,
    pub resets_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Limits {
    /// Fenêtre glissante de 5 h.
    pub session: Option<Window>,
    /// Fenêtre de 7 jours, tous modèles.
    pub week: Option<Window>,
    /// Fenêtres de 7 jours propres à un modèle (« Opus », « Sonnet »…), triées par nom.
    pub per_model: Vec<(String, Window)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LimitsError {
    /// Pas de fichier d'identifiants : Claude Code n'est pas connecté à un abonnement.
    NotSignedIn,
    /// Jeton expiré ou refusé : Claude Code le renouvelle à son prochain lancement.
    Expired,
    /// Trop de requêtes ; secondes à attendre si le serveur les donne.
    RateLimited(Option<u64>),
    Network(String),
    Api(String),
}

impl LimitsError {
    /// Détail technique pour le log. Ne contient jamais le jeton.
    pub fn detail(&self) -> String {
        match self {
            LimitsError::NotSignedIn => "identifiants absents".into(),
            LimitsError::Expired => "jeton expiré ou refusé".into(),
            LimitsError::RateLimited(after) => format!("HTTP 429, retry-after {after:?}"),
            LimitsError::Network(detail) | LimitsError::Api(detail) => detail.clone(),
        }
    }
}

impl fmt::Display for LimitsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LimitsError::NotSignedIn => write!(
                f,
                "Limites indisponibles : lance `claude` dans un terminal et fais /login"
            ),
            LimitsError::Expired => {
                write!(
                    f,
                    "Connexion Claude refusée : lance `claude` dans un terminal et fais /login"
                )
            }
            LimitsError::RateLimited(_) => write!(f, "Trop de requêtes, nouvel essai plus tard"),
            LimitsError::Network(_) => write!(f, "Anthropic injoignable, nouvel essai automatique"),
            LimitsError::Api(_) => write!(f, "Réponse illisible, nouvel essai automatique"),
        }
    }
}

const SESSION_KEY: &str = "five_hour";
const WEEK_KEY: &str = "seven_day";
const MODEL_PREFIX: &str = "seven_day_";
/// Fenêtres de 7 jours qui ne sont pas des modèles : déjà comptées ailleurs ou sans intérêt ici.
const NOT_MODELS: [&str; 2] = ["oauth_apps", "cowork"];

/// Lit la réponse de l'endpoint des limites. Permissif : un champ absent, nul ou de
/// mauvais type est ignoré plutôt que de faire échouer tout l'objet.
pub fn parse(body: &str) -> Result<Limits, LimitsError> {
    let root: Map<String, Value> =
        serde_json::from_str(body).map_err(|e| LimitsError::Api(e.to_string()))?;
    let mut limits = Limits {
        session: root.get(SESSION_KEY).and_then(window),
        week: root.get(WEEK_KEY).and_then(window),
        per_model: Vec::new(),
    };
    for (key, value) in &root {
        let Some(model) = key.strip_prefix(MODEL_PREFIX) else {
            continue;
        };
        if NOT_MODELS.contains(&model) {
            continue;
        }
        if let Some(window) = window(value) {
            limits.per_model.push((model_label(model), window));
        }
    }
    limits.per_model.sort_by(|a, b| a.0.cmp(&b.0));
    if limits.session.is_none() && limits.week.is_none() {
        return Err(LimitsError::Api("ni five_hour ni seven_day".into()));
    }
    Ok(limits)
}

fn window(value: &Value) -> Option<Window> {
    let used = value.get("utilization")?.as_f64()?;
    if !used.is_finite() {
        return None;
    }
    let resets_at = value
        .get("resets_at")
        .and_then(Value::as_str)
        .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
        .map(|at| at.with_timezone(&Utc));
    Some(Window {
        used_percent: used.clamp(0.0, 999.0) as f32,
        resets_at,
    })
}

fn model_label(key: &str) -> String {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "five_hour": { "utilization": 42.0, "resets_at": "2026-12-17T19:40:00.123456+00:00" },
        "seven_day": { "utilization": 18.5, "resets_at": "2026-12-21T08:00:00+00:00" },
        "seven_day_oauth_apps": null,
        "seven_day_opus": { "utilization": 7.0, "resets_at": null },
        "seven_day_sonnet": null,
        "seven_day_cowork": { "utilization": 1.0, "resets_at": null },
        "extra_usage": { "is_enabled": false }
    }"#;

    #[test]
    fn reads_session_and_week() {
        let limits = parse(SAMPLE).unwrap();
        let session = limits.session.unwrap();
        assert_eq!(session.used_percent, 42.0);
        assert_eq!(
            session.resets_at.unwrap().to_rfc3339(),
            "2026-12-17T19:40:00.123456+00:00"
        );
        assert_eq!(limits.week.unwrap().used_percent, 18.5);
    }

    #[test]
    fn keeps_only_real_model_windows() {
        let limits = parse(SAMPLE).unwrap();
        assert_eq!(limits.per_model.len(), 1);
        assert_eq!(limits.per_model[0].0, "Opus");
        assert_eq!(limits.per_model[0].1.resets_at, None);
    }

    #[test]
    fn missing_session_is_tolerated() {
        let limits = parse(r#"{"seven_day":{"utilization":3}}"#).unwrap();
        assert!(limits.session.is_none());
        assert_eq!(limits.week.unwrap().used_percent, 3.0);
    }

    #[test]
    fn body_without_any_window_is_an_error() {
        assert!(matches!(
            parse(r#"{"error":"x"}"#),
            Err(LimitsError::Api(_))
        ));
        assert!(matches!(parse("[]"), Err(LimitsError::Api(_))));
    }

    #[test]
    fn absurd_values_are_clamped() {
        let limits =
            parse(r#"{"five_hour":{"utilization":-5},"seven_day":{"utilization":1e9}}"#).unwrap();
        assert_eq!(limits.session.unwrap().used_percent, 0.0);
        assert_eq!(limits.week.unwrap().used_percent, 999.0);
    }
}
