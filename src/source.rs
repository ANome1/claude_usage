//! D'où viennent les données. L'UI et les workers ne connaissent que ces deux traits,
//! ce qui permet le mode démo sans réseau ni fichiers.

use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::time::Duration;

use chrono::{Local, Utc};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use usage_core::credentials::{self, CredentialsError};
use usage_core::limits::{self, Limits, LimitsError};
use usage_core::local::{LocalReader, LocalSnapshot};
use usage_core::{demo, paths::ClaudePaths};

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
    /// le widget ne garde jamais de copie.
    fn token(&self) -> Result<credentials::AccessToken, LimitsError> {
        let mut text = String::new();
        let read = fs::File::open(&self.credentials)
            .and_then(|file| file.take(MAX_CREDENTIALS).read_to_string(&mut text));
        match read {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(LimitsError::NotSignedIn);
            }
            Err(error) => return Err(LimitsError::Api(format!("identifiants non lus : {error}"))),
        }
        let token = credentials::parse(&text).map_err(|error| match error {
            CredentialsError::NoSubscription => LimitsError::NotSignedIn,
            CredentialsError::Unreadable(detail) => {
                LimitsError::Api(format!("identifiants illisibles : {detail}"))
            }
        })?;
        if token.is_expired(Utc::now()) {
            return Err(LimitsError::Expired);
        }
        Ok(token)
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
