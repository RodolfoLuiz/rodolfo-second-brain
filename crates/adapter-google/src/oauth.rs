use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kernel::{Clock, Secret, SecretStore};
use serde_json::Value;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

use crate::encode::form;
use crate::http::{Http, JSON_LIMIT, Reply};
use crate::loopback::Loopback;
use crate::{Browser, Cancellation, Endpoints};

const CLIENT_SECRET: &str = "google.client_secret";
const MARGIN: time::Duration = time::Duration::seconds(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Feature {
    Backup,
    Calendar,
}

impl Feature {
    fn scope(self) -> &'static str {
        match self {
            Self::Backup => "https://www.googleapis.com/auth/drive.file",
            Self::Calendar => "https://www.googleapis.com/auth/calendar.readonly",
        }
    }

    fn refresh_key(self) -> &'static str {
        match self {
            Self::Backup => "google.backup.refresh_token",
            Self::Calendar => "google.calendar.refresh_token",
        }
    }

    fn reconnect_key(self) -> &'static str {
        match self {
            Self::Backup => "google.backup.reconnect",
            Self::Calendar => "google.calendar.reconnect",
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Backup => Self::Calendar,
            Self::Calendar => Self::Backup,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Disconnected,
    Connected,
    ReconnectRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    #[error("nenhuma conta do Google está conectada")]
    NotConnected,
    #[error("a autorização do Google expirou ou foi revogada; reconecte a conta em Configurações")]
    Reconnect,
    #[error("a autorização foi cancelada ou negada; para tentar de novo, escolha conectar e aprove no navegador")]
    Denied,
    #[error("a permissão necessária não foi concedida; conecte de novo e marque a permissão pedida")]
    ScopeNotGranted,
    #[error("a autorização não foi concluída a tempo; tente conectar de novo")]
    TimedOut,
    #[error("autorização cancelada")]
    Cancelled,
    #[error("não foi possível abrir o navegador")]
    Browser,
    #[error("sem conexão com o Google")]
    Unavailable,
    #[error("o Google não respondeu agora; tente de novo depois")]
    Transient,
    #[error("o Google recusou o cliente OAuth; confira o client id e o client secret")]
    Rejected,
    #[error("não foi possível receber a resposta do navegador neste computador")]
    Listener,
    #[error("o cofre de credenciais do Windows falhou")]
    Vault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disconnection {
    // False when Google could not be reached: access must then be removed in the Google account.
    pub revoked: bool,
    pub other_lost: Option<Feature>,
}

struct Tokens {
    access: Secret,
    expires: OffsetDateTime,
    refresh: Option<Secret>,
    scopes: Option<String>,
}

impl Tokens {
    fn grants(&self, feature: Feature) -> bool {
        let granted = self.scopes.as_deref();
        granted.is_none_or(|scopes| scopes.split(' ').any(|scope| scope == feature.scope()))
    }
}

struct Inner {
    endpoints: Endpoints,
    client_id: String,
    secrets: Arc<dyn SecretStore>,
    clock: Arc<dyn Clock>,
    http: Http,
    access: Mutex<BTreeMap<Feature, (Secret, OffsetDateTime)>>,
}

#[derive(Clone)]
pub struct GoogleAuth {
    inner: Arc<Inner>,
}

impl fmt::Debug for GoogleAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GoogleAuth").finish_non_exhaustive()
    }
}

impl GoogleAuth {
    pub fn new(endpoints: Endpoints, client_id: String, secrets: Arc<dyn SecretStore>, clock: Arc<dyn Clock>) -> Self {
        let http = Http::new(endpoints.secure);
        Self {
            inner: Arc::new(Inner {
                endpoints,
                client_id,
                secrets,
                clock,
                http,
                access: Mutex::default(),
            }),
        }
    }

    pub(crate) fn endpoints(&self) -> &Endpoints {
        &self.inner.endpoints
    }

    pub fn set_client_secret(&self, secret: Option<&Secret>) -> Result<(), AuthError> {
        match secret {
            Some(secret) => self.write(CLIENT_SECRET, secret),
            None => self.erase(CLIENT_SECRET),
        }
    }

    pub fn has_client_secret(&self) -> Result<bool, AuthError> {
        Ok(self.read(CLIENT_SECRET)?.is_some())
    }

    // Drops the tokens kept here without revoking the grant, so the person connects again.
    pub fn require_reconnect(&self, feature: Feature) -> Result<(), AuthError> {
        let mut cache = self.cache();
        if self.read(feature.refresh_key())?.is_some() {
            self.write(feature.reconnect_key(), &Secret::new("1".to_owned()))?;
            self.erase(feature.refresh_key())?;
        }
        cache.remove(&feature);
        Ok(())
    }

    pub fn status(&self, feature: Feature) -> Result<Status, AuthError> {
        Ok(if self.read(feature.refresh_key())?.is_some() {
            Status::Connected
        } else if self.read(feature.reconnect_key())?.is_some() {
            Status::ReconnectRequired
        } else {
            Status::Disconnected
        })
    }

    pub fn connect(
        &self,
        feature: Feature,
        browser: &dyn Browser,
        cancel: &Cancellation,
        timeout: Duration,
    ) -> Result<(), AuthError> {
        let (verifier, state) = (random()?, random()?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.expose().as_bytes()));
        let loopback = Loopback::bind()?;
        let redirect = loopback.redirect_uri();
        let query = form(&[
            ("client_id", &self.inner.client_id),
            ("redirect_uri", &redirect),
            ("response_type", "code"),
            ("scope", feature.scope()),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", state.expose()),
            ("prompt", "consent"),
        ]);
        let url = format!("{}?{query}", self.inner.endpoints.authorize);
        browser.open(&url).map_err(|_| AuthError::Browser)?;
        let code = loopback.wait(state.expose(), cancel, timeout)?;

        let tokens = self.request_tokens(&[
            ("grant_type", "authorization_code"),
            ("code", code.expose()),
            ("code_verifier", verifier.expose()),
            ("redirect_uri", &redirect),
        ]);
        let tokens = tokens.map_err(|error| match error {
            AuthError::Reconnect => AuthError::Rejected,
            error => error,
        })?;
        if !tokens.grants(feature) {
            return Err(AuthError::ScopeNotGranted);
        }
        let refresh = tokens.refresh.ok_or(AuthError::Rejected)?;
        let mut cache = self.cache();
        self.write(feature.refresh_key(), &refresh)?;
        self.erase(feature.reconnect_key())?;
        cache.insert(feature, (tokens.access, tokens.expires));
        Ok(())
    }

    pub fn access_token(&self, feature: Feature) -> Result<Secret, AuthError> {
        let mut cache = self.cache();
        if let Some((access, expires)) = cache.get(&feature)
            && self.inner.clock.now_utc() + MARGIN < *expires
        {
            return Ok(access.clone());
        }
        cache.remove(&feature);
        let Some(refresh) = self.read(feature.refresh_key())? else {
            return Err(match self.read(feature.reconnect_key())? {
                Some(_) => AuthError::Reconnect,
                None => AuthError::NotConnected,
            });
        };
        let renewed = self.request_tokens(&[("grant_type", "refresh_token"), ("refresh_token", refresh.expose())]);
        let renewed = renewed.and_then(|tokens| {
            let kept = tokens.grants(feature);
            kept.then_some(tokens).ok_or(AuthError::Reconnect)
        });
        match renewed {
            Ok(tokens) => {
                if let Some(refresh) = &tokens.refresh {
                    self.write(feature.refresh_key(), refresh)?;
                }
                cache.insert(feature, (tokens.access.clone(), tokens.expires));
                Ok(tokens.access)
            }
            Err(AuthError::Reconnect) => {
                self.write(feature.reconnect_key(), &Secret::new("1".to_owned()))?;
                self.erase(feature.refresh_key())?;
                Err(AuthError::Reconnect)
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) fn invalidate(&self, feature: Feature) {
        self.cache().remove(&feature);
    }

    pub fn disconnect(&self, feature: Feature) -> Result<Disconnection, AuthError> {
        let revoked = {
            let mut cache = self.cache();
            let revoked = match self.read(feature.refresh_key())? {
                Some(token) => self.revoke(&token),
                None => true,
            };
            cache.remove(&feature);
            self.erase(feature.refresh_key())?;
            self.erase(feature.reconnect_key())?;
            revoked
        };
        // Google may drop the whole grant of the project, so the other connection is checked.
        let other = feature.other();
        let mut other_lost = None;
        if revoked && self.status(other)? == Status::Connected {
            self.invalidate(other);
            if self.access_token(other).err() == Some(AuthError::Reconnect) {
                other_lost = Some(other);
            }
        }
        Ok(Disconnection { revoked, other_lost })
    }

    fn revoke(&self, token: &Secret) -> bool {
        let body = form(&[("token", token.expose())]);
        match self.post(&self.inner.endpoints.revoke, &body) {
            Ok(reply) => reply.status == 200 || (reply.status == 400 && error_code(&reply) == "invalid_token"),
            Err(_) => false,
        }
    }

    fn post(&self, url: &str, body: &str) -> Result<Reply, AuthError> {
        let headers = [("Content-Type", "application/x-www-form-urlencoded")];
        let sent = self
            .inner
            .http
            .send("POST", url, &headers, Some(body.as_bytes()), JSON_LIMIT);
        sent.map_err(|_| AuthError::Unavailable)
    }

    fn request_tokens(&self, grant: &[(&str, &str)]) -> Result<Tokens, AuthError> {
        let secret = self.read(CLIENT_SECRET)?;
        let mut pairs = grant.to_vec();
        pairs.push(("client_id", &self.inner.client_id));
        if let Some(secret) = &secret {
            pairs.push(("client_secret", secret.expose()));
        }
        let reply = self.post(&self.inner.endpoints.token, &form(&pairs))?;
        match reply.status {
            200 => {}
            400 | 401 if error_code(&reply) == "invalid_grant" => return Err(AuthError::Reconnect),
            429 | 500..=599 => return Err(AuthError::Transient),
            _ => return Err(AuthError::Rejected),
        }
        let body: Value = serde_json::from_slice(&reply.body).map_err(|_| AuthError::Rejected)?;
        let text = |key: &str| body.get(key).and_then(Value::as_str);
        let lifetime = body.get("expires_in").and_then(Value::as_u64).unwrap_or(0);
        let lifetime = time::Duration::seconds(i64::try_from(lifetime.min(86_400)).unwrap_or(0));
        Ok(Tokens {
            access: Secret::new(text("access_token").ok_or(AuthError::Rejected)?.to_owned()),
            expires: self.inner.clock.now_utc() + lifetime,
            refresh: text("refresh_token").map(|token| Secret::new(token.to_owned())),
            scopes: text("scope").map(str::to_owned),
        })
    }

    fn cache(&self) -> MutexGuard<'_, BTreeMap<Feature, (Secret, OffsetDateTime)>> {
        self.inner.access.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn read(&self, key: &str) -> Result<Option<Secret>, AuthError> {
        self.inner.secrets.get(key).map_err(|_| AuthError::Vault)
    }

    fn write(&self, key: &str, secret: &Secret) -> Result<(), AuthError> {
        self.inner.secrets.set(key, secret).map_err(|_| AuthError::Vault)
    }

    fn erase(&self, key: &str) -> Result<(), AuthError> {
        self.inner.secrets.delete(key).map_err(|_| AuthError::Vault)
    }
}

fn error_code(reply: &Reply) -> String {
    let body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    body["error"].as_str().unwrap_or_default().to_owned()
}

fn random() -> Result<Secret, AuthError> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| AuthError::Listener)?;
    Ok(Secret::new(URL_SAFE_NO_PAD.encode(bytes)))
}
