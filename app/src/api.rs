//! The shop's database (Supabase): sign-in, reads and writes over its REST API.
//!
//! The address and the publishable key are baked in when the app is built. Every request after
//! sign-in carries the staff member's own token, so the database's staff-only rules apply.

use dioxus::prelude::*;
use gloo_timers::future::TimeoutFuture;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};

use crate::local;

const URL: Option<&str> = option_env!("SUPABASE_URL");
const KEY: Option<&str> = option_env!("SUPABASE_PUBLISHABLE_KEY");
const SESSION_KEY: &str = "bnc.session";
/// Supabase returns at most this many rows per request.
const PAGE: usize = 1000;

pub fn configured() -> bool {
    URL.is_some_and(|u| !u.is_empty()) && KEY.is_some_and(|k| !k.is_empty())
}

fn base() -> &'static str {
    URL.unwrap_or("").trim_end_matches('/')
}

fn key() -> &'static str {
    KEY.unwrap_or("")
}

pub fn realtime_url() -> Option<String> {
    let mut url = reqwest::Url::parse(base()).ok()?;
    let scheme = match url.scheme() { "https" => "wss", "http" => "ws", _ => return None };
    url.set_scheme(scheme).ok()?;
    url.set_path("/realtime/v1/websocket");
    url.query_pairs_mut().clear().append_pair("apikey", key()).append_pair("vsn", "1.0.0");
    Some(url.into())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub access_token: String,
    pub refresh_token: String,
    /// Seconds since 1970.
    pub expires_at: i64,
    pub user_id: String,
    pub email: String,
}

pub fn stored_session() -> Option<Session> {
    local::load(SESSION_KEY)
}

#[derive(Clone, Debug, PartialEq)]
pub enum ApiError {
    Offline,
    SignedOut,
    NotStaff,
    WrongPassword,
    /// The stock tables haven't been added to the database yet.
    MissingTables,
    Server(u16, String),
}

impl ApiError {
    /// Worth trying again later, as opposed to a request the database will never take.
    pub fn retry_later(&self) -> bool {
        match self {
            ApiError::Offline | ApiError::SignedOut | ApiError::MissingTables => true,
            ApiError::Server(code, _) => *code >= 500 || *code == 408 || *code == 429,
            ApiError::NotStaff | ApiError::WrongPassword => false,
        }
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Offline => write!(f, "No internet connection."),
            ApiError::SignedOut => write!(f, "You were signed out. Please sign in again."),
            ApiError::NotStaff => write!(f, "This account isn't a staff account."),
            ApiError::WrongPassword => write!(f, "Wrong email or password."),
            ApiError::MissingTables => {
                write!(f, "The stock tables aren't in the database yet.")
            }
            ApiError::Server(code, msg) => write!(f, "{msg} (error {code})"),
        }
    }
}

/// The readable part of an error reply.
fn message(text: &str) -> String {
    let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    for k in ["msg", "message", "error_description", "error"] {
        if let Some(s) = v.get(k).and_then(Value::as_str) {
            if !s.is_empty() {
                return s.to_string();
            }
        }
    }
    if text.trim().is_empty() {
        "The database didn't answer".into()
    } else {
        text.chars().take(160).collect()
    }
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    refresh_token: String,
    #[serde(default)]
    expires_at: Option<i64>,
    #[serde(default)]
    expires_in: Option<i64>,
    user: TokenUser,
}

#[derive(Deserialize)]
struct TokenUser {
    id: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    app_metadata: Value,
}

async fn token(grant: &str, body: Value) -> Result<Session, ApiError> {
    let resp = reqwest::Client::new()
        .post(format!("{}/auth/v1/token?grant_type={grant}", base()))
        .header("apikey", key())
        .json(&body)
        .send()
        .await
        .map_err(|_| ApiError::Offline)?;
    let status = resp.status().as_u16();
    let text = resp.text().await.map_err(|_| ApiError::Offline)?;
    if !(200..300).contains(&status) {
        let msg = message(&text);
        return Err(match status {
            400 | 401 if grant == "password" && msg.to_lowercase().contains("invalid") => {
                ApiError::WrongPassword
            }
            400 | 401 | 403 if grant == "refresh_token" => ApiError::SignedOut,
            _ => ApiError::Server(status, msg),
        });
    }
    let reply: TokenReply = serde_json::from_str(&text)
        .map_err(|e| ApiError::Server(status, format!("Unexpected sign-in reply: {e}")))?;
    if reply.user.app_metadata.get("role").and_then(Value::as_str) != Some("staff") {
        return Err(ApiError::NotStaff);
    }
    let now = local::now_ms() / 1000;
    Ok(Session {
        expires_at: reply.expires_at.unwrap_or(now + reply.expires_in.unwrap_or(3600)),
        access_token: reply.access_token,
        refresh_token: reply.refresh_token,
        user_id: reply.user.id,
        email: reply.user.email.unwrap_or_default(),
    })
}

pub async fn sign_in(email: &str, password: &str) -> Result<Session, ApiError> {
    let session = token("password", json!({ "email": email, "password": password })).await?;
    local::save(SESSION_KEY, &session);
    Ok(session)
}

/// How an insert treats a row whose id is already there.
#[derive(Clone, Copy, PartialEq)]
pub enum OnConflict {
    /// Replace it with the new values.
    Replace,
}

/// A handle for requests as the signed-in staff member.
#[derive(Clone, Copy, PartialEq)]
pub struct Api {
    pub session: Signal<Option<Session>>,
    pub refreshing: Signal<bool>,
}

impl Api {
    pub fn signed_in(&self) -> bool {
        self.session.peek().is_some()
    }

    pub fn email(&self) -> String {
        self.session.peek().as_ref().map(|s| s.email.clone()).unwrap_or_default()
    }

    pub fn sign_out(&self) {
        local::remove(SESSION_KEY);
        let mut s = self.session;
        s.set(None);
    }

    /// The staff member's token, renewed first when it's about to run out.
    pub async fn bearer(&self) -> Result<String, ApiError> {
        loop {
            let current = self.session.peek().clone().ok_or(ApiError::SignedOut)?;
            if current.expires_at - local::now_ms() / 1000 > 90 {
                return Ok(current.access_token);
            }
            if *self.refreshing.peek() {
                TimeoutFuture::new(50).await;
                continue;
            }
            // Refresh tokens rotate. A foreground edit, Realtime heartbeat and REST
            // reload must never try to rotate the same token at the same time.
            struct Refresh(Signal<bool>);
            impl Drop for Refresh {
                fn drop(&mut self) { self.0.set(false); }
            }
            let mut gate = Refresh(self.refreshing);
            gate.0.set(true);
            let reply = token("refresh_token", json!({ "refresh_token": &current.refresh_token })).await;
            if !self.session.peek().as_ref().is_some_and(|s| s.refresh_token == current.refresh_token) {
                return Err(ApiError::SignedOut);
            }
            return match reply {
                Ok(fresh) => {
                    local::save(SESSION_KEY, &fresh);
                    let t = fresh.access_token.clone();
                    let mut s = self.session;
                    s.set(Some(fresh));
                    Ok(t)
                }
                Err(ApiError::SignedOut) | Err(ApiError::NotStaff) => {
                    self.sign_out();
                    Err(ApiError::SignedOut)
                }
                Err(e) => Err(e),
            };
        }
    }

    fn url(path: &str) -> String {
        format!("{}/rest/v1/{path}", base())
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> Result<String, ApiError> {
        let bearer = self.bearer().await?;
        let resp = req
            .header("apikey", key())
            .header("X-Client-Info", "brew-ni-cat-stock")
            .bearer_auth(&bearer)
            .send()
            .await
            .map_err(|_| ApiError::Offline)?;
        let status = resp.status().as_u16();
        let text = resp.text().await.map_err(|_| ApiError::Offline)?;
        if (200..300).contains(&status) {
            return Ok(text);
        }
        let code = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("code").and_then(Value::as_str).map(String::from))
            .unwrap_or_default();
        Err(match status {
            401 => {
                if self.session.peek().as_ref().is_some_and(|s| s.access_token == bearer) {
                    self.sign_out();
                }
                ApiError::SignedOut
            }
            _ if code == "PGRST205" || code == "PGRST202" || code == "42P01" => ApiError::MissingTables,
            _ => ApiError::Server(status, message(&text)),
        })
    }

    /// Every row a query matches, a page at a time. The query must have an `order=`.
    pub async fn select<T: DeserializeOwned>(&self, table: &str, query: &str) -> Result<Vec<T>, ApiError> {
        let mut out = Vec::new();
        loop {
            let url = format!("{}?{query}&limit={PAGE}&offset={}", Self::url(table), out.len());
            let text = self.send(reqwest::Client::new().get(url)).await?;
            let rows: Vec<T> = serde_json::from_str(&text)
                .map_err(|e| ApiError::Server(200, format!("Unexpected reply from {table}: {e}")))?;
            let n = rows.len();
            out.extend(rows);
            if n < PAGE {
                return Ok(out);
            }
        }
    }

    pub async fn insert<B: Serialize + ?Sized>(&self, table: &str, rows: &B, on_conflict: OnConflict) -> Result<(), ApiError> {
        let (url, prefer) = match on_conflict {
            OnConflict::Replace => (
                format!("{}?on_conflict=id", Self::url(table)),
                "resolution=merge-duplicates,return=minimal",
            ),
        };
        let req = reqwest::Client::new().post(url).header("Prefer", prefer).json(rows);
        self.send(req).await.map(|_| ())
    }

    /// Changes the rows a filter matches, e.g. `update("inv_items", "id=eq.…", …)`.
    pub async fn update<B: Serialize + ?Sized>(&self, table: &str, filter: &str, changes: &B) -> Result<(), ApiError> {
        let req = reqwest::Client::new()
            .patch(format!("{}?{filter}", Self::url(table)))
            .header("Prefer", "return=minimal")
            .json(changes);
        self.send(req).await.map(|_| ())
    }

    pub async fn delete(&self, table: &str, filter: &str) -> Result<(), ApiError> {
        let req = reqwest::Client::new()
            .delete(format!("{}?{filter}", Self::url(table)))
            .header("Prefer", "return=minimal");
        self.send(req).await.map(|_| ())
    }

    /// Calls a stable read-only database function.
    pub async fn read_rpc<T: DeserializeOwned>(&self, name: &str) -> Result<T, ApiError> {
        let req = reqwest::Client::new().get(Self::url(&format!("rpc/{name}")));
        let text = self.send(req).await?;
        serde_json::from_str(&text).map_err(|_| ApiError::Server(200, "Unexpected stock setup reply".into()))
    }

    /// Calls a database function.
    pub async fn rpc<B: Serialize + ?Sized>(&self, name: &str, args: &B) -> Result<(), ApiError> {
        let req = reqwest::Client::new().post(Self::url(&format!("rpc/{name}"))).json(args);
        self.send(req).await.map(|_| ())
    }
}
