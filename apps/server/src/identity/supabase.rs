//! Supabase verifies identity. Only the board grants access to a workspace.
use super::{Actor, App, Db, Error, Result, bearer, invitation_hash};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
};
use reqwest::{Client, Url, header::HeaderValue, redirect::Policy};
use serde::Deserialize;
use std::{env, time::Duration};
use uuid::Uuid;

#[derive(Clone)]
pub(crate) struct Supabase {
    client: Client,
    endpoint: Url,
    key: HeaderValue,
}

#[derive(Deserialize)]
struct User {
    id: Uuid,
    role: String,
    is_anonymous: bool,
}

impl Supabase {
    pub(crate) fn from_env() -> Result<Option<Self>> {
        match (
            env::var("BOARD_SUPABASE_URL"),
            env::var("BOARD_SUPABASE_PUBLISHABLE_KEY"),
        ) {
            (Err(env::VarError::NotPresent), Err(env::VarError::NotPresent)) => Ok(None),
            (Ok(url), Ok(key)) => Self::new(&url, &key).map(Some),
            _ => Err(Error::bad("incomplete_supabase_config")),
        }
    }

    fn new(url: &str, key: &str) -> Result<Self> {
        let mut endpoint = Url::parse(url).map_err(|_| Error::bad("invalid_supabase_url"))?;
        let local = endpoint.scheme() == "http"
            && endpoint.host_str() == Some("127.0.0.1")
            && endpoint.port().is_some();
        if (!local && endpoint.scheme() != "https")
            || !endpoint.has_host()
            || endpoint.port() == Some(0)
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.path() != "/"
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
        {
            return Err(Error::bad("invalid_supabase_url"));
        }
        endpoint.set_path("/auth/v1/user");
        if !key
            .strip_prefix("sb_publishable_")
            .is_some_and(|value| !value.is_empty() && value.bytes().all(|b| b.is_ascii_graphic()))
        {
            return Err(Error::bad("invalid_supabase_key"));
        }
        let key = HeaderValue::from_str(key).map_err(|_| Error::bad("invalid_supabase_key"))?;
        let client = Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| Error::internal())?;
        Ok(Self {
            client,
            endpoint,
            key,
        })
    }

    pub(super) async fn user_id(&self, token: &str) -> Result<Uuid> {
        if token.starts_with("cb_")
            || token.starts_with("sb_")
            || !token.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(Error::unauthorized());
        }
        let unavailable = || Error {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "auth_unavailable",
        };
        let response = self
            .client
            .get(self.endpoint.clone())
            .header("apikey", self.key.clone())
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| unavailable())?;
        match response.status() {
            StatusCode::OK => (),
            StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                return Err(Error::unauthorized());
            }
            _ => return Err(unavailable()),
        }
        let user: User = response.json().await.map_err(|_| unavailable())?;
        if user.is_anonymous || user.role != "authenticated" || user.id.is_nil() {
            return Err(Error::unauthorized());
        }
        Ok(user.id)
    }
}

#[derive(sqlx::FromRow)]
struct Membership {
    #[sqlx(flatten)]
    actor: Actor,
    revoked: bool,
}

pub(super) async fn member(db: &mut Db, uid: Uuid) -> Result<Option<Actor>> {
    let binding: Option<Membership> = sqlx::query_as(
        "SELECT id, workspace_id, name, role, channel_id, permission, revoked
         FROM principals WHERE supabase_user_id=$1 FOR SHARE",
    )
    .bind(uid)
    .fetch_optional(db)
    .await?;
    match binding {
        Some(binding) if binding.revoked => Err(Error::unauthorized()),
        Some(binding) => Ok(Some(binding.actor)),
        None => Ok(None),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Session {
    name: Option<String>,
    invite_token: Option<String>,
}

pub(super) async fn session(
    State(app): State<App>,
    headers: HeaderMap,
    input: std::result::Result<Json<Session>, JsonRejection>,
) -> Result<Json<Actor>> {
    let auth = app.supabase.as_ref().ok_or_else(Error::not_found)?;
    let Json(input) = input.map_err(|_| Error::bad("invalid_input"))?;
    let uid = auth.user_id(bearer(&headers)?).await?;
    let mut tx = app.pool.begin().await?;
    // Serialize the first login across API replicas, even before a row exists.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(uid.to_string())
        .execute(&mut *tx)
        .await?;
    let claiming = input.invite_token.is_some();
    let actor = match (member(&mut tx, uid).await?, input.invite_token) {
        (Some(actor), None) => actor,
        (Some(_), Some(_)) => return Err(Error::conflict("already_bound")),
        (None, Some(token)) => sqlx::query_as(
            "UPDATE principals SET supabase_user_id=$1, token_hash=NULL
             WHERE token_hash=$2 AND role='member' AND NOT revoked AND supabase_user_id IS NULL
             RETURNING id, workspace_id, name, role, channel_id, permission",
        )
        .bind(uid)
        .bind(invitation_hash(&token))
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(Error::forbidden)?,
        (None, None) => {
            let name = input.name.as_deref().unwrap_or("Owner").trim();
            if name.is_empty() || name.len() > 100 || name.contains('\0') {
                return Err(Error::bad("invalid_input"));
            }
            let workspace = Uuid::new_v4().to_string();
            sqlx::query("INSERT INTO workspaces(id,name) VALUES ($1,'My workspace')")
                .bind(&workspace)
                .execute(&mut *tx)
                .await?;
            sqlx::query_as(
                "INSERT INTO principals(id,workspace_id,name,role,supabase_user_id)
                 VALUES ($1,$2,$3,'owner',$4) RETURNING id, workspace_id, name, role, channel_id, permission",
            )
            .bind(Uuid::new_v4().to_string())
            .bind(workspace)
            .bind(name)
            .bind(uid)
            .fetch_one(&mut *tx)
            .await?
        }
    };
    tx.commit().await?;
    if claiming {
        app.notify(&actor.workspace_id, None);
    }
    Ok(Json(actor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        response::{IntoResponse, Redirect},
        routing::get,
    };
    use serde_json::json;

    const KEY: &str = "sb_publishable_test";

    #[test]
    fn accepts_only_trusted_origins_and_publishable_keys() {
        let local = "http://127.0.0.1:54321";
        assert!(Supabase::new(local, KEY).is_ok());
        assert!(Supabase::new("https://example.org/", KEY).is_ok());
        for origin in [
            "http://example.org",
            "http://127.0.0.1",
            "http://127.0.0.1:54321@other.example.org",
            "https://key@example.org",
            "https://example.org/other",
            "https://example.org/?token=query",
            "https://example.org/#fragment",
        ] {
            assert!(Supabase::new(origin, KEY).is_err(), "{origin}");
        }
        for key in ["", "sb_secret_test", "sb_publishable_", "sb_publishable_\n"] {
            assert!(Supabase::new(local, key).is_err());
        }
    }

    #[tokio::test]
    async fn uses_only_verified_human_identity_and_fails_closed() {
        let id = Uuid::new_v4();
        let user = move |headers: HeaderMap| async move {
            assert_eq!(headers["apikey"], KEY);
            let token = headers["authorization"].to_str().unwrap();
            match token {
                "Bearer expired" => return StatusCode::UNAUTHORIZED.into_response(),
                "Bearer redirect" => return Redirect::temporary("/fallback").into_response(),
                "Bearer down" => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                _ => (),
            }
            Json(json!({
                "id": id,
                "role": if token == "Bearer service" {"service_role"} else {"authenticated"},
                "is_anonymous": token == "Bearer anon",
                "user_metadata": {"id": Uuid::new_v4(), "role": "owner"},
            }))
            .into_response()
        };
        let app = Router::new()
            .route("/auth/v1/user", get(user))
            .route("/fallback", get(user));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let auth =
            Supabase::new(&format!("http://{}", listener.local_addr().unwrap()), KEY).unwrap();
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        assert_eq!(auth.user_id("human").await.unwrap(), id);
        for token in ["cb_member", "sb_secret_test", "anon", "service", "expired"] {
            assert_eq!(
                auth.user_id(token).await.unwrap_err().status,
                StatusCode::UNAUTHORIZED
            );
        }
        for token in ["down", "redirect"] {
            assert_eq!(
                auth.user_id(token).await.unwrap_err().status,
                StatusCode::SERVICE_UNAVAILABLE
            );
        }
        task.abort();
    }
}
