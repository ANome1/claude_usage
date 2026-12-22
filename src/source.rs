//! D'où viennent les données. L'UI et les workers ne connaissent que ces deux traits,
//! ce qui permet le mode démo sans réseau ni fichiers.

use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::time::Duration;

use chrono::{Local, Utc};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use usage_core::credentials::{self, Credentials, CredentialsError, MergeError};
use usage_core::limits::{self, Limits, LimitsError};
use usage_core::local::{LocalReader, LocalSnapshot};
use usage_core::{demo, paths::ClaudePaths};

use crate::journal;

pub trait LimitsSource: Send + 'static {
    fn fetch(&mut self) -> Result<Limits, LimitsError>;
}

pub trait LocalSource: Send + 'static {
    fn read(&mut self) -> LocalSnapshot;
}

/// Endpoint que Claude Code interroge pour `/usage`. Non documenté : s'il change,
/// le widget affiche « réponse illisible » et le reste continue de marcher.
const ENDPOINT: &str = "https://api.anthropic.com/api/oauth/usage";
const BETA_HEADER: &str = "oauth-2025-04-20";
/// Renouvellement du jeton, comme le fait Claude Code (client public de la CLI).
const TOKEN_URL: &str = "https://platform.claude.com/v1/oauth/token";
const CLIENT_ID: &str = "9d1c250a-e61b-44d9-88ed-5944d1962f5e";
const MAX_BODY: u64 = 256 * 1024;
const MAX_CREDENTIALS: u64 = 64 * 1024;

pub struct UsageApi {
    agent: Agent,
    credentials: PathBuf,
}

impl UsageApi {
    pub fn new(paths: &ClaudePaths) -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent: Agent = Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(Duration::from_secs(15)))
            .http_status_as_error(false)
            .user_agent(concat!("claude-usage-widget/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Self {
            agent,
            credentials: paths.credentials(),
        }
    }

    /// Relit le fichier à chaque appel : Claude Code renouvelle le jeton de son côté,
    /// le widget ne garde jamais de copie. S'il a expiré (Claude Code n'a pas tourné
    /// depuis des heures), le widget le renouvelle lui-même et réécrit le fichier, pour
    /// que Claude Code reparte du nouveau jeton.
    fn token(&self) -> Result<credentials::AccessToken, LimitsError> {
        let credentials =
            credentials::read(&self.read_credentials()?).map_err(|error| match error {
                CredentialsError::NoSubscription => LimitsError::NotSignedIn,
                CredentialsError::Unreadable(detail) => {
                    LimitsError::Api(format!("identifiants illisibles : {detail}"))
                }
            })?;
        if !credentials.needs_refresh(Utc::now()) {
            return Ok(credentials.access);
        }
        self.refresh(credentials)
    }

    fn read_credentials(&self) -> Result<String, LimitsError> {
        let mut text = String::new();
        let read = fs::File::open(&self.credentials)
            .and_then(|file| file.take(MAX_CREDENTIALS).read_to_string(&mut text));
        match read {
            Ok(_) => Ok(text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(LimitsError::NotSignedIn),
            Err(error) => Err(LimitsError::Api(format!("identifiants non lus : {error}"))),
        }
    }

    fn refresh(&self, credentials: Credentials) -> Result<credentials::AccessToken, LimitsError> {
        let Some(used) = credentials.refresh else {
            return Err(LimitsError::Expired);
        };
        // Sans droit d'écriture, renouveler ferait perdre à Claude Code son jeton de
        // renouvellement (il ne sert qu'une fois) : mieux vaut ne rien tenter.
        fs::OpenOptions::new()
            .append(true)
            .open(&self.credentials)
            .map_err(|error| LimitsError::Api(format!("identifiants non modifiables : {error}")))?;

        let body = serde_json::json!({
            "grant_type": "refresh_token",
            "refresh_token": used.expose(),
            "client_id": CLIENT_ID,
        });
        let mut response = self
            .agent
            .post(TOKEN_URL)
            .header("anthropic-beta", BETA_HEADER)
            .header("Accept", "application/json")
            .send_json(&body)
            .map_err(|error| LimitsError::Network(error.to_string()))?;
        match response.status().as_u16() {
            200 => {}
            // Jeton de renouvellement refusé : seule une reconnexion dans Claude Code aide.
            400 | 401 | 403 => return Err(LimitsError::Expired),
            429 => return Err(LimitsError::RateLimited(None)),
            code => return Err(LimitsError::Api(format!("renouvellement : HTTP {code}"))),
        }
        let text = response
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_string()
            .map_err(|error| LimitsError::Network(error.to_string()))?;
        let refreshed = credentials::parse_refresh(&text, Utc::now()).map_err(LimitsError::Api)?;

        // Relu juste avant d'écrire : si Claude Code a renouvelé entre-temps, sa version
        // reste et le widget la reprend au prochain passage.
        let current = self.read_credentials()?;
        match credentials::merge_refreshed(&current, &used, &refreshed) {
            Ok(updated) => self.write_credentials(&updated)?,
            Err(MergeError::Changed) => {
                journal::info(
                    "jeton renouvelé par Claude Code pendant le renouvellement du widget",
                );
            }
            Err(MergeError::Unreadable) => {
                return Err(LimitsError::Api("identifiants illisibles".into()));
            }
        }
        journal::info("jeton Claude Code renouvelé par le widget");
        Ok(refreshed.access)
    }

    /// Écrit à côté puis remplace : Claude Code ne lit jamais un fichier à moitié écrit.
    fn write_credentials(&self, text: &str) -> Result<(), LimitsError> {
        let temp = self.credentials.with_extension("json.claude-usage.tmp");
        let result = fs::write(&temp, text).and_then(|()| fs::rename(&temp, &self.credentials));
        if let Err(error) = result {
            let _ = fs::remove_file(&temp);
            return Err(LimitsError::Api(format!(
                "identifiants non réécrits : {error}"
            )));
        }
        Ok(())
    }
}

impl LimitsSource for UsageApi {
    fn fetch(&mut self) -> Result<Limits, LimitsError> {
        let token = self.token()?;
        let auth = format!("Bearer {}", token.expose());
        let mut response = self
            .agent
            .get(ENDPOINT)
            .header("Authorization", &auth)
            .header("anthropic-beta", BETA_HEADER)
            .header("Accept", "application/json")
            .call()
            .map_err(|error| LimitsError::Network(error.to_string()))?;
        match response.status().as_u16() {
            200 => {}
            401 | 403 => return Err(LimitsError::Expired),
            429 => {
                let after = response
                    .headers()
                    .get("retry-after")
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| value.trim().parse().ok());
                return Err(LimitsError::RateLimited(after));
            }
            code => return Err(LimitsError::Api(format!("HTTP {code}"))),
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_string()
            .map_err(|error| LimitsError::Network(error.to_string()))?;
        limits::parse(&body)
    }
}

impl LocalSource for LocalReader {
    fn read(&mut self) -> LocalSnapshot {
        LocalReader::read(self, Local::now())
    }
}

/// Mode démo : `CLAUDE_USAGE_DEMO=1`.
pub struct Demo;

impl LimitsSource for Demo {
    fn fetch(&mut self) -> Result<Limits, LimitsError> {
        Ok(demo::limits(Utc::now()))
    }
}

impl LocalSource for Demo {
    fn read(&mut self) -> LocalSnapshot {
        demo::local(Local::now())
    }
}
