//! Passwords travel only to the configured Auth origin. The board receives
//! short-lived access tokens, never the password or rotating refresh token.
mod oauth;
use super::{
    Api, Client, Method, OFFLINE, Person, RequestBuilder, Result, UNAUTHORIZED, client, origin_url,
};
pub use oauth::{PendingLogin, Social};
use serde::Deserialize;
use serde_json::json;
use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct Supabase {
    board: String,
    auth: String,
    key: String,
}

#[derive(Default)]
pub struct Login {
    pub create: bool,
    pub email: String,
    pub password: String,
    pub name: String,
    pub invitation: String,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: String,
    expires_in: u64,
    user: Option<User>,
}

#[derive(Deserialize)]
struct User {
    email: Option<String>,
}

struct Session {
    tokens: Tokens,
    refresh_at: SystemTime,
}

#[derive(Clone)]
pub(super) enum Credential {
    Board(String),
    Human(Arc<Human>),
}

pub(super) struct Human {
    provider: Supabase,
    session: Mutex<Option<Session>>,
}

impl Supabase {
    pub fn new(board: &str, auth: &str, key: String) -> Result<Self> {
        let board = origin_url(board, true)?;
        let auth = origin_url(auth, true)?;
        if !key
            .strip_prefix("sb_publishable_")
            .is_some_and(|value| !value.is_empty() && value.bytes().all(|c| c.is_ascii_graphic()))
        {
            return Err("Configure a Supabase publishable key for the desktop.".into());
        }
        Ok(Self {
            board: format!("{board}v1"),
            auth: format!("{auth}auth/v1"),
            key,
        })
    }

    fn post(&self, client: &Client, endpoint: &str) -> RequestBuilder {
        client
            .post(format!("{}/{endpoint}", self.auth))
            .header("apikey", &self.key)
    }

    pub async fn connect(self, login: Login) -> Result<Api> {
        let client = client()?;
        let endpoint = if login.create {
            "signup"
        } else {
            "token?grant_type=password"
        };
        let request = self
            .post(&client, endpoint)
            .json(&json!({"email": login.email.trim(), "password":login.password}));
        let name = login.name;
        let invitation = login.invitation;
        let create = login.create;
        drop(login.password);
        let session = Session::exchange(request).await.map_err(|e| {
            if e != UNAUTHORIZED {
                e
            } else if create {
                "Could not create account. Check the email and password or sign in.".into()
            } else {
                "Sign-in failed. Check the email and password.".into()
            }
        })?;
        self.authenticated(client, session)
            .bind(&name, &invitation)
            .await
    }

    fn authenticated(self, client: Client, session: Session) -> Api {
        Api {
            client,
            base: self.board.clone(),
            credential: Credential::Human(Arc::new(Human {
                provider: self,
                session: Mutex::new(Some(session)),
            })),
        }
    }
}

impl Api {
    async fn bind(self, name: &str, invitation: &str) -> Result<Self> {
        let mut binding = json!({});
        if !name.trim().is_empty() {
            binding["name"] = json!(name.trim());
        }
        if !invitation.is_empty() {
            binding["invite_token"] = json!(invitation.trim());
        }
        let result = self
            .request(Method::POST, "session")
            .await?
            .json(&binding)
            .send()
            .await;
        let message = match result {
            Ok(response) if response.status().is_success() => {
                if response.json::<Person>().await.is_ok() {
                    return Ok(self);
                }
                "Unexpected workspace response."
            }
            Ok(response) if response.status().as_u16() == 409 => {
                "This account already has a workspace. Sign in without an invite."
            }
            Ok(response)
                if response.status().as_u16() == 403 && binding.get("invite_token").is_some() =>
            {
                "Could not join. Sign in again with a valid member invitation."
            }
            Ok(response) if response.status().is_client_error() => {
                "Workspace access denied. Contact your workspace owner."
            }
            _ => "Could not reach the workspace. Sign in again when the server is available.",
        };
        let _ = self.logout().await;
        Err(message.into())
    }
}

impl Session {
    async fn exchange(request: RequestBuilder) -> Result<Self> {
        let start = SystemTime::now();
        let response = request.send().await.map_err(|_| OFFLINE)?;
        if !response.status().is_success() {
            return Err(match response.status().as_u16() {
                429 => super::RATE_LIMITED,
                400..=499 => UNAUTHORIZED,
                _ => OFFLINE,
            }
            .into());
        }
        let tokens: Tokens = response
            .json()
            .await
            .map_err(|_| "No session returned. Confirm your email if required, then sign in.")?;
        if tokens.access_token.is_empty()
            || tokens.refresh_token.is_empty()
            || tokens.expires_in == 0
        {
            return Err(UNAUTHORIZED.into());
        }
        let margin = (tokens.expires_in / 4).min(60);
        let refresh_at = start
            .checked_add(Duration::from_secs(tokens.expires_in - margin))
            .ok_or(UNAUTHORIZED)?;
        Ok(Self { tokens, refresh_at })
    }
}

impl Credential {
    pub(super) async fn token(&self, client: &Client) -> Result<String> {
        match self {
            Self::Board(token) => Ok(token.clone()),
            Self::Human(human) => {
                // Cloned API handles launch requests concurrently. Rotate only once
                // and let all other requests observe the replacement refresh token.
                let mut current = human.session.lock().await;
                let session = current.as_mut().ok_or(UNAUTHORIZED)?;
                if SystemTime::now() >= session.refresh_at {
                    let request = human
                        .provider
                        .post(client, "token?grant_type=refresh_token")
                        .json(&json!({"refresh_token":session.tokens.refresh_token}));
                    *session = Session::exchange(request).await?;
                }
                Ok(session.tokens.access_token.clone())
            }
        }
    }
}

impl Api {
    pub async fn logout(self) -> Result<()> {
        if let Credential::Human(human) = self.credential
            && let Some(session) = human.session.lock().await.take()
        {
            let response = human
                .provider
                .post(&self.client, "logout?scope=local")
                .bearer_auth(session.tokens.access_token)
                .send()
                .await;
            if !response.is_ok_and(|r| r.status().is_success()) {
                return Err("Signed out locally. Could not confirm sign-out with Supabase.".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "sb_publishable_fixture";

    #[test]
    fn requires_trusted_origins_and_only_a_publishable_key() {
        let origin = "http://127.0.0.1:54321";
        for invalid in [
            "http://localhost:54321",
            "http://127.0.0.1",
            "http://127.0.0.1:0",
            "http://example.org",
            "https://user@example.org",
            "https://example.org/path",
            "https://example.org/?key=fixture",
        ] {
            assert!(Supabase::new(origin, invalid, KEY.into()).is_err());
            assert!(Supabase::new(invalid, origin, KEY.into()).is_err());
        }
        for invalid in [
            "",
            "sb_publishable_",
            "sb_secret_fixture",
            "sb_publishable_\n",
        ] {
            assert!(Supabase::new(origin, origin, invalid.into()).is_err());
        }
        assert!(Supabase::new(origin, "https://example.org/", KEY.into()).is_ok());
    }

    #[tokio::test]
    async fn cloned_requests_rotate_once_and_share_logout() {
        use axum::{
            Json, Router,
            http::{HeaderMap, Uri},
            routing::post,
        };
        use serde_json::Value;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let rotation = Arc::new(AtomicUsize::new(0));
        let count = rotation.clone();
        let token = move |uri: Uri, headers: HeaderMap, Json(data): Json<Value>| async move {
            assert_eq!(headers["apikey"], KEY);
            assert!(!headers.contains_key("authorization"));
            let n = match uri.query() {
                Some("grant_type=password") => {
                    assert_eq!(
                        data,
                        json!({"email":"test@example.org", "password":"fixture password"})
                    );
                    0
                }
                Some("grant_type=refresh_token") => {
                    let index = count.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(data, json!({"refresh_token":format!("refresh{index}")}));
                    index + 1
                }
                _ => panic!("unexpected grant"),
            };
            Json(
                json!({"access_token":format!("access{n}"), "refresh_token":format!("refresh{n}"), "expires_in":3600}),
            )
        };
        let bind = |headers: HeaderMap, Json(data): Json<Value>| async move {
            assert!(!headers.contains_key("apikey"));
            assert_eq!(headers["authorization"], "Bearer access0");
            assert_eq!(data, json!({"invite_token":"invitation"}));
            Json(json!({"id":"member", "workspace_id":"test", "name":"Test", "role":"member"}))
        };
        let logout = |uri: Uri, headers: HeaderMap| async move {
            assert_eq!(uri.query(), Some("scope=local"));
            assert_eq!(headers["authorization"], "Bearer access2");
            assert_eq!(headers["apikey"], KEY);
        };
        let app = Router::new()
            .route("/auth/v1/token", post(token))
            .route("/v1/session", post(bind))
            .route("/auth/v1/logout", post(logout));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let provider = Supabase::new(&origin, &origin, KEY.into()).unwrap();
        let api = provider
            .connect(Login {
                email: " test@example.org ".into(),
                password: "fixture password".into(),
                invitation: "invitation".into(),
                ..Login::default()
            })
            .await
            .unwrap();
        let other = api.clone();
        let Credential::Human(human) = &api.credential else {
            panic!("expected human session")
        };
        for n in 1..=2 {
            human.session.lock().await.as_mut().unwrap().refresh_at = SystemTime::UNIX_EPOCH;
            let (first, second) = tokio::join!(
                api.credential.token(&api.client),
                other.credential.token(&other.client),
            );
            assert_eq!(first.unwrap(), format!("access{n}"));
            assert_eq!(second.unwrap(), format!("access{n}"));
            assert_eq!(rotation.load(Ordering::SeqCst), n);
        }
        other.logout().await.unwrap();
        assert_eq!(
            api.credential.token(&api.client).await.unwrap_err(),
            UNAUTHORIZED
        );
        task.abort();
    }
}
