//! Network and disk operations run on the Iced Tokio executor.
mod agents;
mod auth;
pub use agents::mcp_endpoint;
use auth::Credential;
pub use auth::{Login, PendingLogin, Supabase};
use reqwest::{Client, Method, RequestBuilder, Url, redirect::Policy};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

pub type Result<T> = std::result::Result<T, String>;
const MAX_FILE: usize = 16 * 1024 * 1024;
pub const OFFLINE: &str = "Server unreachable. Check the address and connection.";
pub const AUTH_BUSY: &str = "Authentication service unavailable. Try again shortly.";
pub const RATE_LIMITED: &str = "Too many attempts. Please wait before trying again.";
pub const UNAUTHORIZED: &str = "Session unavailable. Please sign in again.";

#[derive(Clone)]
pub struct Api {
    client: Client,
    base: String,
    credential: Credential,
}

#[derive(Clone, Deserialize, Default)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub role: String,
    pub channel_id: Option<String>,
    pub sponsor_id: Option<String>,
    pub last_seen_at: Option<String>,
    pub permission: Option<String>,
    #[serde(default)]
    pub pending: bool,
}

#[derive(Clone, Deserialize)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub context: String,
    pub cursor: i64,
}

#[derive(Clone, Deserialize)]
pub struct Link {
    pub object_id: String,
    pub relation: String,
}

#[derive(Clone, Deserialize)]
pub struct Post {
    pub body: String,
    pub actor_id: String,
    pub created_at: String,
}

#[derive(Clone, Deserialize)]
pub struct Experiment {
    pub id: String,
    pub outcome: String,
    pub summary: String,
    #[serde(default)]
    pub metrics: Vec<Value>,
}

#[derive(Clone, Deserialize)]
pub struct Handoff {
    pub recipient_id: String,
    pub question: String,
    pub next_action: String,
}

#[derive(Clone, Deserialize)]
pub struct Idea {
    pub id: String,
    pub title: String,
    pub hypothesis: String,
    pub status: String,
    pub owner_id: String,
    pub revision: i64,
    #[serde(default)]
    pub links: Vec<Link>,
    pub latest_result: Option<String>,
    #[serde(default)]
    pub messages: Vec<Post>,
    #[serde(default)]
    pub experiments: Vec<Experiment>,
    #[serde(default)]
    pub handoffs: Vec<Handoff>,
    pub next_offset: Option<usize>,
    #[serde(skip)]
    pub files: Vec<File>,
    #[serde(skip)]
    pub more_files: bool,
}

#[derive(Clone, Deserialize)]
pub struct File {
    pub id: String,
    pub filename: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
    pub external_uri: Option<String>,
    pub idea_id: Option<String>,
    pub experiment_id: Option<String>,
}

#[derive(Clone, Deserialize, Default)]
pub struct Directory {
    pub actor: Person,
    pub items: Vec<Channel>,
}

#[derive(Clone, Default)]
pub struct Project {
    pub channel: Option<Channel>,
    pub ideas: Vec<Idea>,
    pub files: Vec<File>,
    pub posts: Vec<Post>,
    pub detail: Option<Idea>,
    pub older: Option<usize>,
    pub more_ideas: bool,
    pub more_files: bool,
}

#[derive(Clone)]
pub struct Snapshot {
    pub directory: Directory,
    pub people: Vec<Person>,
    pub project: Option<Project>,
}

#[derive(Deserialize)]
struct Page<T> {
    items: Vec<T>,
    next_offset: Option<usize>,
}

async fn body(request: RequestBuilder, limit: usize) -> Result<Vec<u8>> {
    let mut response = request.send().await.map_err(|_| OFFLINE)?;
    if response.status() == 401 {
        return Err(UNAUTHORIZED.into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| OFFLINE)? {
        if bytes.len() + chunk.len() > limit {
            return Err("Server response exceeds the desktop limit.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    if !response.status().is_success() {
        let error = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
        let code = error["error"].as_str().unwrap_or("request_failed");
        if response.status() == 503 && code == "auth_unavailable" {
            return Err(AUTH_BUSY.into());
        }
        return Err(format!(
            "{} · {}",
            response.status(),
            code.chars().take(80).collect::<String>()
        ));
    }
    Ok(bytes)
}

async fn decode<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
    let data = body(request, 16 * 1024 * 1024).await?;
    serde_json::from_slice(&data)
        .map_err(|_| "Unexpected API response. Check the server version.".into())
}

fn origin_url(origin: &str, strict: bool) -> Result<Url> {
    let url = Url::parse(origin.trim()).map_err(|_| "Enter an HTTP or HTTPS server origin.")?;
    let local = url.host_str() == Some("127.0.0.1")
        || (!strict && matches!(url.host_str(), Some("localhost" | "[::1]")));
    if (strict && (url.port() == Some(0) || (url.scheme() == "http" && url.port().is_none())))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https" || (url.scheme() == "http" && local))
    {
        return Err("Use an HTTPS origin or loopback HTTP, without path or credentials.".into());
    }
    Ok(url)
}

fn client() -> Result<Client> {
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| "Cannot initialize HTTP.".into())
}

impl Api {
    pub fn new(origin: &str, token: &str) -> Result<Self> {
        let url = origin_url(origin, false)?;
        if token.trim().is_empty() {
            return Err("Enter your access token.".into());
        }
        Ok(Self {
            client: client()?,
            base: format!("{}v1", url.as_str()),
            credential: Credential::Board(token.trim().into()),
        })
    }

    async fn request(&self, method: Method, path: &str) -> Result<RequestBuilder> {
        Ok(self
            .client
            .request(method, format!("{}/{}", self.base, path))
            .bearer_auth(self.credential.token(&self.client).await?))
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        decode(self.request(Method::GET, path).await?).await
    }

    pub async fn detail(&self, channel: &str, id: &str) -> Result<Idea> {
        let detail_url = format!("ideas/{id}");
        let files_url = format!("channels/{channel}/artifacts?idea_id={id}");
        let (mut idea, files) = tokio::try_join!(
            self.get::<Idea>(&detail_url),
            self.get::<Page<File>>(&files_url)
        )?;
        idea.files = files.items;
        idea.more_files = files.next_offset.is_some();
        Ok(idea)
    }

    pub async fn load(
        self,
        channel: String,
        selected: String,
        previous: Option<i64>,
        offset: usize,
    ) -> Result<Snapshot> {
        let (directory, people): (Directory, Page<Person>) =
            tokio::try_join!(self.get("channels"), self.get("principals"))?;
        let active = directory
            .items
            .iter()
            .find(|item| item.id == channel)
            .or_else(|| directory.items.first())
            .cloned();
        let project = match active {
            Some(active) if active.id == channel && previous == Some(active.cursor) => None,
            Some(active) => {
                let path = format!("channels/{}", active.id);
                let detail = async {
                    if selected.is_empty() || active.id != channel {
                        Ok(None)
                    } else {
                        self.detail(&active.id, &selected).await.map(Some)
                    }
                };
                let ideas = async {
                    let mut all = Vec::new();
                    let mut start = 0;
                    loop {
                        let page: Page<Idea> = self
                            .get(&format!("{path}/ideas?offset={start}&limit=200"))
                            .await?;
                        all.extend(page.items);
                        match page.next_offset {
                            Some(n) if n > start && all.len() < 1000 => start = n,
                            more => break Result::Ok((all, more.is_some())),
                        }
                    }
                };
                let files_url = format!("{path}/artifacts");
                let posts_url = format!("{path}/messages?offset={offset}&limit=100");
                let ((ideas, more_ideas), files, mut posts, detail) = tokio::try_join!(
                    ideas,
                    self.get::<Page<File>>(&files_url),
                    self.get::<Page<Post>>(&posts_url),
                    detail
                )?;
                posts.items.reverse();
                Some(Project {
                    channel: Some(active),
                    ideas,
                    files: files.items,
                    more_files: files.next_offset.is_some(),
                    posts: posts.items,
                    older: posts.next_offset,
                    detail,
                    more_ideas,
                })
            }
            None => Some(Project::default()),
        };
        Ok(Snapshot {
            directory,
            people: people.items,
            project,
        })
    }

    pub async fn write(&self, method: Method, path: &str, payload: Value) -> Result<Value> {
        let request = self
            .request(method, path)
            .await?
            .header("Idempotency-Key", Uuid::new_v4().to_string())
            .json(&payload);
        // A response can be lost after commit. Retry commands with the same receipt key.
        let retry = if path.starts_with("channels/")
            || path.starts_with("ideas/")
            || path.starts_with("artifacts/")
        {
            request.try_clone()
        } else {
            None
        };
        match (decode(request).await, retry) {
            (Err(e), Some(request)) if e == OFFLINE => decode(request).await,
            (result, _) => result,
        }
    }

    pub async fn upload(&self, channel: &str, scope: Value) -> Result<Value> {
        let Some(handle) = rfd::AsyncFileDialog::new().pick_file().await else {
            return Ok(Value::Null);
        };
        let mut data = Vec::new();
        let file = tokio::fs::File::open(handle.path())
            .await
            .map_err(|_| "Cannot open the file.")?;
        file.take(MAX_FILE as u64 + 1)
            .read_to_end(&mut data)
            .await
            .map_err(|_| "Cannot read the file.")?;
        if data.len() > MAX_FILE {
            return Err("Maximum desktop upload is 16 MiB.".into());
        }
        let mut metadata = json!({"size":data.len(),"filename":handle.file_name(),"sha256":hex::encode(Sha256::digest(&data))});
        for key in ["idea_id", "experiment_id"] {
            if scope[key].is_string() {
                metadata[key] = scope[key].clone();
            }
        }
        let reserved = self
            .write(
                Method::POST,
                &format!("channels/{channel}/artifacts"),
                metadata,
            )
            .await?;
        let id = reserved["id"].as_str().ok_or("Missing upload ID.")?;
        body(
            self.request(Method::PUT, &format!("artifacts/{id}/content"))
                .await?
                .body(data),
            1024 * 1024,
        )
        .await?;
        self.write(Method::POST, &format!("artifacts/{id}/finalize"), json!({}))
            .await
    }

    pub async fn download(&self, file: &File) -> Result<Value> {
        let name = file
            .filename
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("artifact");
        let Some(handle) = rfd::AsyncFileDialog::new()
            .set_file_name(name)
            .save_file()
            .await
        else {
            return Ok(Value::Null);
        };
        let data = body(
            self.request(Method::GET, &format!("artifacts/{}/content", file.id))
                .await?,
            MAX_FILE,
        )
        .await?;
        if file.size != Some(data.len() as u64)
            || Some(hex::encode(Sha256::digest(&data))) != file.sha256
        {
            return Err("Artifact integrity check failed.".into());
        }
        let mut dest = tokio::fs::File::create_new(handle.path())
            .await
            .map_err(|_| "Choose a new, writable destination. Existing files are protected.")?;
        dest.write_all(&data)
            .await
            .map_err(|_| "Could not save artifact.")?;
        dest.flush()
            .await
            .map_err(|_| "Could not finish saving artifact.")?;
        Ok(json!({"id":file.id}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restricts_transport_and_embedded_credentials() {
        for url in [
            "http://example.org",
            "https://user@example.org",
            "https://example.org/?foo",
            "https://example.org/v1",
            "file:///tmp/key",
        ] {
            assert!(Api::new(url, "fixture").is_err());
        }
        for url in [
            "https://example.org",
            "http://localhost:3000",
            "http://127.0.0.1:3000/",
            "http://[::1]:3000",
        ] {
            assert!(Api::new(url, "fixture").is_ok());
        }
        assert!(Api::new("https://example.org", " ").is_err());
    }
}
