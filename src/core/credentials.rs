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

/// Jeton de renouvellement de Claude Code : même discrétion que `AccessToken`.
pub struct RefreshToken(String);

impl RefreshToken {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for RefreshToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RefreshToken([REDACTED])")
    }
}

/// Ce que le widget lit dans `.credentials.json`.
#[derive(Debug)]
pub struct Credentials {
    pub access: AccessToken,
    /// Absent si Claude Code n'en a pas écrit : le widget ne peut alors pas renouveler.
    pub refresh: Option<RefreshToken>,
}

/// Renouvelle un peu avant l'échéance, pour ne pas envoyer un jeton qui expire en route.
pub const REFRESH_MARGIN_SECONDS: i64 = 60;

impl Credentials {
    pub fn needs_refresh(&self, now: DateTime<Utc>) -> bool {
        self.access
            .is_expired(now + chrono::Duration::seconds(REFRESH_MARGIN_SECONDS))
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
    refresh_token: Option<String>,
    /// Millisecondes depuis l'epoch Unix.
    expires_at: Option<i64>,
}

/// Lit le contenu de `.credentials.json` tel que Claude Code l'écrit sous Windows.
pub fn parse(text: &str) -> Result<AccessToken, CredentialsError> {
    read(text).map(|credentials| credentials.access)
}

/// Comme `parse`, avec le jeton de renouvellement.
pub fn read(text: &str) -> Result<Credentials, CredentialsError> {
    let file: File =
        serde_json::from_str(text).map_err(|e| CredentialsError::Unreadable(e.to_string()))?;
    let oauth = file
        .claude_ai_oauth
        .ok_or(CredentialsError::NoSubscription)?;
    let secret = oauth
        .access_token
        .filter(|token| !token.trim().is_empty())
        .ok_or(CredentialsError::NoSubscription)?;
    Ok(Credentials {
        access: AccessToken {
            secret,
            expires_at: oauth.expires_at.and_then(DateTime::from_timestamp_millis),
        },
        refresh: oauth
            .refresh_token
            .filter(|token| !token.trim().is_empty())
            .map(RefreshToken),
    })
}

/// Réponse du serveur OAuth à un renouvellement.
pub struct Refreshed {
    pub access: AccessToken,
    /// Le serveur remplace en général le jeton de renouvellement : l'ancien ne sert plus.
    pub refresh: Option<RefreshToken>,
}

impl fmt::Debug for Refreshed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Refreshed")
            .field("access", &self.access)
            .field("refresh", &self.refresh)
            .finish()
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: f64,
}

/// Lit la réponse du serveur OAuth. Le message d'erreur ne cite jamais le corps, qui
/// contient les jetons.
pub fn parse_refresh(body: &str, now: DateTime<Utc>) -> Result<Refreshed, String> {
    let response: TokenResponse =
        serde_json::from_str(body).map_err(|_| "réponse de renouvellement illisible".to_owned())?;
    if response.access_token.trim().is_empty() {
        return Err("réponse de renouvellement sans jeton".into());
    }
    let lifetime = chrono::Duration::milliseconds((response.expires_in.max(0.0) * 1000.0) as i64);
    Ok(Refreshed {
        access: AccessToken {
            secret: response.access_token,
            expires_at: Some(now + lifetime),
        },
        refresh: response
            .refresh_token
            .filter(|token| !token.trim().is_empty())
            .map(RefreshToken),
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum MergeError {
    /// Claude Code a changé le fichier entre-temps : c'est sa version qui compte.
    Changed,
    Unreadable,
}

/// Le contenu à réécrire dans `.credentials.json` : seuls le jeton, le jeton de
/// renouvellement et l'échéance changent, tout le reste du fichier est gardé tel quel.
/// Refuse si le jeton de renouvellement n'est plus `used` : Claude Code a renouvelé de
/// son côté pendant ce temps.
pub fn merge_refreshed(
    text: &str,
    used: &RefreshToken,
    refreshed: &Refreshed,
) -> Result<String, MergeError> {
    let mut document: serde_json::Value =
        serde_json::from_str(text).map_err(|_| MergeError::Unreadable)?;
    let oauth = document
        .get_mut("claudeAiOauth")
        .and_then(serde_json::Value::as_object_mut)
        .ok_or(MergeError::Unreadable)?;
    let current = oauth
        .get("refreshToken")
        .and_then(serde_json::Value::as_str);
    if current != Some(used.expose()) {
        return Err(MergeError::Changed);
    }
    oauth.insert(
        "accessToken".into(),
        refreshed.access.expose().to_owned().into(),
    );
    if let Some(refresh) = &refreshed.refresh {
        oauth.insert("refreshToken".into(), refresh.expose().to_owned().into());
    }
    if let Some(at) = refreshed.access.expires_at {
        oauth.insert("expiresAt".into(), at.timestamp_millis().into());
    }
    serde_json::to_string(&document).map_err(|_| MergeError::Unreadable)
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

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_797_530_000, 0).unwrap()
    }

    #[test]
    fn reads_refresh_token_and_hides_it() {
        let credentials = read(SAMPLE).unwrap();
        let refresh = credentials.refresh.as_ref().unwrap();
        assert_eq!(refresh.expose(), "faux-jeton-renouvellement");
        assert!(!format!("{credentials:?}").contains("faux-jeton"));
    }

    #[test]
    fn refreshes_a_minute_before_expiry() {
        let credentials = read(SAMPLE).unwrap();
        let expiry = DateTime::from_timestamp(1_797_526_800, 0).unwrap();
        assert!(!credentials.needs_refresh(expiry - chrono::Duration::seconds(120)));
        assert!(credentials.needs_refresh(expiry - chrono::Duration::seconds(30)));
        assert!(credentials.needs_refresh(expiry + chrono::Duration::hours(9)));
    }

    #[test]
    fn reads_the_token_server_answer() {
        let body = r#"{"access_token":"faux-nouveau","refresh_token":"faux-nouveau-renouv","expires_in":28800.0,"token_type":"Bearer"}"#;
        let refreshed = parse_refresh(body, now()).unwrap();
        assert_eq!(refreshed.access.expose(), "faux-nouveau");
        assert_eq!(refreshed.refresh.unwrap().expose(), "faux-nouveau-renouv");
        assert_eq!(
            refreshed.access.expires_at.unwrap(),
            now() + chrono::Duration::hours(8)
        );
    }

    #[test]
    fn unreadable_token_answer_does_not_quote_it() {
        let error = parse_refresh(r#"{"access_token":"faux-secret"}"#, now()).unwrap_err();
        assert!(!error.contains("faux-secret"), "{error}");
    }

    #[test]
    fn merge_keeps_everything_else() {
        let credentials = read(SAMPLE).unwrap();
        let refreshed = parse_refresh(
            r#"{"access_token":"faux-nouveau","refresh_token":"faux-nouveau-renouv","expires_in":3600}"#,
            now(),
        )
        .unwrap();
        let text =
            merge_refreshed(SAMPLE, credentials.refresh.as_ref().unwrap(), &refreshed).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let oauth = &value["claudeAiOauth"];
        assert_eq!(oauth["accessToken"], "faux-nouveau");
        assert_eq!(oauth["refreshToken"], "faux-nouveau-renouv");
        assert_eq!(oauth["expiresAt"], (now().timestamp() + 3600) * 1000);
        assert_eq!(oauth["subscriptionType"], "max");
        assert_eq!(oauth["scopes"][1], "user:profile");
        let again = read(&text).unwrap();
        assert!(!again.needs_refresh(now()));
    }

    #[test]
    fn merge_keeps_old_refresh_token_when_none_comes_back() {
        let credentials = read(SAMPLE).unwrap();
        let refreshed = parse_refresh(
            r#"{"access_token":"faux-nouveau","expires_in":3600}"#,
            now(),
        )
        .unwrap();
        let text =
            merge_refreshed(SAMPLE, credentials.refresh.as_ref().unwrap(), &refreshed).unwrap();
        assert!(text.contains("faux-jeton-renouvellement"));
    }

    #[test]
    fn merge_backs_off_when_claude_code_refreshed_meanwhile() {
        let credentials = read(SAMPLE).unwrap();
        let refreshed = parse_refresh(
            r#"{"access_token":"faux-nouveau","expires_in":3600}"#,
            now(),
        )
        .unwrap();
        let newer = SAMPLE.replace("faux-jeton-renouvellement", "faux-autre");
        assert_eq!(
            merge_refreshed(&newer, credentials.refresh.as_ref().unwrap(), &refreshed),
            Err(MergeError::Changed)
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
