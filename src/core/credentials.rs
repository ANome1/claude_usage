use std::fmt;

use chrono::{DateTime, Utc};
use serde::Deserialize;

/// Jeton OAuth de Claude Code. `Debug` ne l'affiche jamais : il ne doit finir ni dans
/// un log, ni dans un message d'erreur.
pub struct AccessToken {
    secret: String,
    pub expires_at: Option<DateTime<Utc>>,
}

impl AccessToken {
    pub fn expose(&self) -> &str {
        &self.secret
    }

    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        self.expires_at.is_some_and(|at| at <= now)
    }
}

impl fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessToken")
            .field("secret", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum CredentialsError {
    /// Pas de connexion à un abonnement Claude dans le fichier (clé API seule, ou fichier vide).
    NoSubscription,
    Unreadable(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    claude_ai_oauth: Option<OAuth>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OAuth {
    access_token: Option<String>,
    /// Millisecondes depuis l'epoch Unix.
    expires_at: Option<i64>,
}

/// Lit le contenu de `.credentials.json` tel que Claude Code l'écrit sous Windows.
pub fn parse(text: &str) -> Result<AccessToken, CredentialsError> {
    let file: File =
        serde_json::from_str(text).map_err(|e| CredentialsError::Unreadable(e.to_string()))?;
    let oauth = file
        .claude_ai_oauth
        .ok_or(CredentialsError::NoSubscription)?;
    let secret = oauth
        .access_token
        .filter(|token| !token.trim().is_empty())
        .ok_or(CredentialsError::NoSubscription)?;
    Ok(AccessToken {
        secret,
        expires_at: oauth.expires_at.and_then(DateTime::from_timestamp_millis),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "claudeAiOauth": {
            "accessToken": "faux-jeton-acces",
            "refreshToken": "faux-jeton-renouvellement",
            "expiresAt": 1797526800000,
            "scopes": ["user:inference", "user:profile"],
            "subscriptionType": "max"
        }
    }"#;

    #[test]
    fn reads_token_and_expiry() {
        let token = parse(SAMPLE).unwrap();
        assert_eq!(token.expose(), "faux-jeton-acces");
        assert_eq!(token.expires_at.unwrap().timestamp(), 1_797_526_800);
    }

    #[test]
    fn debug_never_shows_the_secret() {
        let token = parse(SAMPLE).unwrap();
        let shown = format!("{token:?}");
        assert!(!shown.contains("faux-jeton"), "{shown}");
        assert!(shown.contains("[REDACTED]"));
    }

    #[test]
    fn expiry_is_compared_to_now() {
        let token = parse(SAMPLE).unwrap();
        let before = DateTime::from_timestamp(1_797_526_799, 0).unwrap();
        let after = DateTime::from_timestamp(1_797_526_801, 0).unwrap();
        assert!(!token.is_expired(before));
        assert!(token.is_expired(after));
    }

    #[test]
    fn api_key_only_file_means_no_subscription() {
        assert_eq!(parse("{}").unwrap_err(), CredentialsError::NoSubscription);
        assert_eq!(
            parse(r#"{"claudeAiOauth":{"accessToken":"  "}}"#).unwrap_err(),
            CredentialsError::NoSubscription
        );
    }

    #[test]
    fn garbage_is_unreadable_not_a_panic() {
        assert!(matches!(
            parse("pas du json"),
            Err(CredentialsError::Unreadable(_))
        ));
    }
}
