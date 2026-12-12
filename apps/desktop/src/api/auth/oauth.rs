//! Native browser sign-in. Only the random callback path and PKCE challenge
//! leave the app before code exchange. Workspace invitations stay in the UI.
use super::{Api, Result, Session, Supabase, client};
use crate::api::{AUTH_BUSY, OFFLINE, body};
use axum::{
    Router,
    extract::Query,
    http::{HeaderMap, Method, StatusCode, Uri, header},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::Url;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::{net::TcpListener, sync::mpsc, time::timeout};
use uuid::Uuid;

const ADDRESS: &str = "127.0.0.1:3311";
const CANCELLED: &str = "Browser sign-in was cancelled or denied. Please try again.";
const OPEN_ERROR: &str = "Could not open the default browser. Check your browser settings.";

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Social {
    GitHub,
    Google,
}

impl Social {
    pub fn name(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::Google => "Google",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::Google => "google",
        }
    }
}

#[derive(Clone)]
pub struct PendingLogin {
    api: Api,
    email: String,
}

impl PendingLogin {
    pub fn email(&self) -> &str {
        &self.email
    }

    pub async fn finish(self, name: String, invitation: String) -> Result<Api> {
        self.api.bind(&name, &invitation).await
    }

    pub async fn cancel(self) -> Result<()> {
        self.api.logout().await
    }
}

impl Supabase {
    pub async fn providers(&self) -> Result<Vec<Social>> {
        let request = client()?
            .get(format!("{}/settings", self.auth))
            .header("apikey", &self.key);
        let bytes = body(request, 64 * 1024)
            .await
            .map_err(|error| if error == OFFLINE { OFFLINE } else { AUTH_BUSY })?;
        let settings: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| AUTH_BUSY)?;
        let external = settings["external"].as_object().ok_or(AUTH_BUSY)?;
        Ok([Social::GitHub, Social::Google]
            .into_iter()
            .filter(|p| external.get(p.id()).and_then(|v| v.as_bool()) == Some(true))
            .collect())
    }

    pub async fn social(self, provider: Social) -> Result<PendingLogin> {
        let listener = TcpListener::bind(ADDRESS)
            .await
            .map_err(|_| "Cannot listen on port 3311. Close other sign-in attempts and retry.")?;
        self.browser_login(provider, listener, |url| {
            webbrowser::open(url.as_str()).is_ok()
        })
        .await
    }

    async fn browser_login(
        self,
        provider: Social,
        listener: TcpListener,
        open: impl FnOnce(Url) -> bool + Send + 'static,
    ) -> Result<PendingLogin> {
        let host = listener.local_addr().map_err(|_| OPEN_ERROR)?.to_string();
        let path = format!("/auth/callback/{}", Uuid::new_v4().simple());
        // Three independent UUIDs yield 366 random bits in 96 PKCE-safe bytes.
        let verifier: String = (0..3)
            .map(|_| Uuid::new_v4().simple().to_string())
            .collect();
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let mut url = Url::parse(&format!("{}/authorize", self.auth)).map_err(|_| AUTH_BUSY)?;
        url.query_pairs_mut()
            .append_pair("provider", provider.id())
            .append_pair("redirect_to", &format!("http://{host}{path}"))
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "s256");

        let code = timeout(Duration::from_secs(180), async move {
            if !tokio::task::spawn_blocking(move || open(url))
                .await
                .unwrap_or(false)
            {
                return Err(OPEN_ERROR.into());
            }
            callback(listener, host, path).await
        })
        .await
        .map_err(|_| "Browser sign-in timed out. Please try again.")??;

        let client = client()?;
        let request = self
            .post(&client, "token?grant_type=pkce")
            .json(&json!({"auth_code": code, "code_verifier": verifier}));
        let mut session = Session::exchange(request).await?;
        let email = session.tokens.user.take().and_then(|user| user.email);
        let api = self.authenticated(client, session);
        let Some(email) =
            email.filter(|e| !e.trim().is_empty() && !e.chars().any(char::is_control))
        else {
            let _ = api.logout().await;
            return Err("No email was returned. Allow email access and try again.".into());
        };
        Ok(PendingLogin { api, email })
    }
}

#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    error: Option<String>,
}

async fn callback(listener: TcpListener, host: String, path: String) -> Result<String> {
    let (sender, mut receiver) = mpsc::channel(1);
    let origin = format!("http://{host}");
    let router = Router::new().fallback(
        move |method: Method, uri: Uri, headers: HeaderMap| async move {
            if method != Method::GET
                || uri.authority().is_some()
                || uri.path() != path
                || headers.get(header::HOST).is_none_or(|v| v != host.as_str())
                || headers
                    .get(header::ORIGIN)
                    .is_some_and(|v| v != origin.as_str())
            {
                return Err(StatusCode::NOT_FOUND);
            }
            let Query(query) =
                Query::<Callback>::try_from_uri(&uri).map_err(|_| StatusCode::BAD_REQUEST)?;
            let result = match (query.code, query.error) {
                (Some(code), None)
                    if !code.is_empty()
                        && code.len() <= 1024
                        && code.bytes().all(|b| b.is_ascii_graphic()) =>
                {
                    Ok(code)
                }
                (None, Some(_)) => Err(CANCELLED.to_owned()),
                _ => return Err(StatusCode::BAD_REQUEST),
            };
            sender.try_send(result).map_err(|_| StatusCode::GONE)?;
            Ok((
                [
                    (header::CACHE_CONTROL, "no-store"),
                    (header::REFERRER_POLICY, "no-referrer"),
                    (
                        header::CONTENT_SECURITY_POLICY,
                        "default-src 'none'; frame-ancestors 'none'",
                    ),
                ],
                "Return to Collaborative Board to continue. You can close this tab.",
            ))
        },
    );

    // Keep the listener inside the cancellable task. Dropping this future on
    // timeout, cancellation or the first callback releases the port.
    tokio::select! {
        result = receiver.recv() => result.ok_or(OPEN_ERROR)?,
        _ = axum::serve(listener, router) => Err(OPEN_ERROR.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json,
        routing::{get, post},
    };
    use serde_json::Value;
    use std::collections::HashMap;
    use tokio::sync::oneshot;

    const KEY: &str = "sb_publishable_fixture";

    #[tokio::test]
    async fn browser_login_proves_possession_and_waits_for_invite_confirmation() {
        let (send, mut events) = mpsc::unbounded_channel();
        let exchange = send.clone();
        let claim = send.clone();
        let settings = |headers: HeaderMap| async move {
            assert_eq!(headers["apikey"], KEY);
            Json(json!({"external":{"github":true, "google":false,"email":true}}))
        };
        let token = move |uri: Uri, headers: HeaderMap, Json(input): Json<Value>| async move {
            assert_eq!(uri.query(), Some("grant_type=pkce"));
            assert_eq!(headers["apikey"], KEY);
            assert_eq!(input["auth_code"], "callback-code");
            let verifier = input["code_verifier"].as_str().unwrap();
            assert!((43..=128).contains(&verifier.len()));
            exchange
                .send(URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())))
                .unwrap();
            Json(
                json!({"access_token":"access","refresh_token":"refresh","expires_in":3600,
                "user":{"email":"test@example.org"}}),
            )
        };
        let bind = move |headers: HeaderMap, Json(input): Json<Value>| async move {
            assert_eq!(headers["authorization"], "Bearer access");
            assert_eq!(input, json!({"invite_token":"invitation"}));
            claim.send("bound".into()).unwrap();
            Json(json!({"id":"member","name":"Test","role":"member"}))
        };
        let logout = move |headers: HeaderMap| async move {
            assert_eq!(headers["authorization"], "Bearer access");
            send.send("cancelled".into()).unwrap();
        };
        let app = Router::new()
            .route("/auth/v1/settings", get(settings))
            .route("/auth/v1/token", post(token))
            .route("/auth/v1/logout", post(logout))
            .route("/v1/session", post(bind));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let auth = Supabase::new(&origin, &origin, KEY.into()).unwrap();
        assert_eq!(auth.providers().await.unwrap(), [Social::GitHub]);
        let browser = client().unwrap();
        for provider in [Social::GitHub, Social::Google] {
            let (launch, url) = oneshot::channel();
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let task = tokio::spawn(
                auth.clone()
                    .browser_login(provider, listener, move |url| launch.send(url).is_ok()),
            );
            let url = url.await.unwrap();
            assert_eq!(url.path(), "/auth/v1/authorize");
            let params: HashMap<_, _> = url.query_pairs().collect();
            assert_eq!(params.len(), 4);
            assert_eq!(params["provider"], provider.id());
            assert_eq!(params["code_challenge_method"], "s256");
            let redirect = &params["redirect_to"];
            assert!(redirect.starts_with(&format!("http://{address}/auth/callback/")));
            let callback = format!("{redirect}?code=callback-code");
            for invalid in [
                browser.get(format!("http://{address}/auth/callback/wrong?code=invalid")),
                browser.get(&callback).header(header::HOST, "example.org"),
                browser
                    .get(&callback)
                    .header(header::ORIGIN, "https://example.org"),
                browser.post(&callback),
                browser.get(format!("{callback}&code=second")),
                browser.get(format!("{callback}&error=denied")),
            ] {
                assert!(invalid.send().await.unwrap().status().is_client_error());
            }
            let response = browser.get(callback).send().await.unwrap();
            assert!(response.status().is_success());
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
            assert!(!response.text().await.unwrap().contains("callback-code"));
            let pending = task.await.unwrap().unwrap();
            assert_eq!(pending.email(), "test@example.org");
            assert_eq!(events.try_recv().unwrap(), params["code_challenge"]);
            assert!(events.try_recv().is_err());
            if provider == Social::GitHub {
                pending
                    .finish(String::new(), "invitation".into())
                    .await
                    .unwrap();
                assert_eq!(events.try_recv().unwrap(), "bound");
            } else {
                pending.cancel().await.unwrap();
                assert_eq!(events.try_recv().unwrap(), "cancelled");
            }
        }
        server.abort();
    }

    #[tokio::test]
    async fn cancelling_browser_wait_releases_the_callback_port() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let auth = Supabase::new("https://example.org", "https://example.org", KEY.into()).unwrap();
        let (launch, ready) = oneshot::channel();
        let task = tokio::spawn(
            auth.browser_login(Social::Google, listener, move |_| launch.send(()).is_ok()),
        );
        ready.await.unwrap();
        task.abort();
        assert!(task.await.is_err());
        assert!(TcpListener::bind(address).await.is_ok());
    }
}
