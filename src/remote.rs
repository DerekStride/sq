use crate::cli::commands::auth::{normalize_server, token_for_server};
use anyhow::{Context, Result};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DEFAULT_SERVER: &str = "https://sq.stride.host";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteConfig {
    pub server: String,
    pub queue_id: String,
}

#[derive(Debug, Deserialize)]
pub struct RemoteQueueSummary {
    pub id: String,
    pub name: String,
    pub role: String,
}

pub struct RemoteSnapshot {
    pub contents: Vec<u8>,
    pub etag: String,
}

pub struct RemoteFileBackend {
    api: RemoteApi,
    queue_id: String,
    snapshot: RemoteSnapshot,
    conflict_dir: PathBuf,
}

impl RemoteFileBackend {
    pub fn connect(config: RemoteConfig, conflict_dir: PathBuf) -> Result<Self> {
        let api = RemoteApi::new(&config.server)?;
        let snapshot = api.get_file(&config.queue_id)?;
        Ok(Self {
            api,
            queue_id: config.queue_id,
            snapshot,
            conflict_dir,
        })
    }

    pub fn contents(&self) -> &[u8] {
        &self.snapshot.contents
    }

    pub fn replace(&mut self, contents: Vec<u8>) -> Result<()> {
        if contents == self.snapshot.contents {
            return Ok(());
        }

        match self
            .api
            .put_file(&self.queue_id, &self.snapshot.etag, &contents)?
        {
            ReplaceResult::Stored(etag) => {
                self.snapshot = RemoteSnapshot { contents, etag };
                Ok(())
            }
            ReplaceResult::Conflict => {
                let latest = self.api.get_file(&self.queue_id)?;
                let (attempted_path, latest_path) =
                    save_conflict(&self.conflict_dir, &contents, &latest.contents)?;
                self.snapshot = latest;
                anyhow::bail!(
                    "Remote queue changed while this command was running.\nLatest remote version: {}\nRejected local version: {}\nRe-run the command against the latest queue.",
                    latest_path.display(),
                    attempted_path.display()
                )
            }
        }
    }
}

pub struct RemoteApi {
    server: String,
    token: String,
    client: Client,
}

impl RemoteApi {
    pub fn new(server: &str) -> Result<Self> {
        let server = normalize_server(server)?;
        let token = token_for_server(&server)?.with_context(|| {
            format!("Not authenticated with {server}. Run `sq auth login --server {server}`.")
        })?;
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("sq/", env!("CARGO_PKG_VERSION")))
            .build()
            .context("Failed to initialize HTTP client")?;
        Ok(Self {
            server,
            token,
            client,
        })
    }

    pub fn create_queue(&self, name: &str) -> Result<RemoteQueueSummary> {
        let response = self
            .client
            .post(self.endpoint("/api/v1/queues"))
            .bearer_auth(&self.token)
            .json(&serde_json::json!({ "name": name }))
            .send()
            .context("Failed to create remote queue")?;
        self.decode_json(response, "create remote queue")
    }

    pub fn list_queues(&self) -> Result<Vec<RemoteQueueSummary>> {
        let response = self
            .client
            .get(self.endpoint("/api/v1/queues"))
            .bearer_auth(&self.token)
            .send()
            .context("Failed to list remote queues")?;
        self.decode_json(response, "list remote queues")
    }

    pub fn add_member(&self, queue_id: &str, login: &str, role: &str) -> Result<()> {
        let response = self
            .client
            .post(self.endpoint(&format!("/api/v1/queues/{queue_id}/members")))
            .bearer_auth(&self.token)
            .json(&serde_json::json!({ "login": login, "role": role }))
            .send()
            .context("Failed to add remote queue member")?;
        ensure_success(&response, "add remote queue member")
    }

    pub fn get_file(&self, queue_id: &str) -> Result<RemoteSnapshot> {
        let response = self
            .client
            .get(self.file_endpoint(queue_id))
            .bearer_auth(&self.token)
            .send()
            .context("Failed to download remote queue")?;
        ensure_success(&response, "download remote queue")?;
        let etag = response
            .headers()
            .get(reqwest::header::ETAG)
            .context("Remote queue response omitted its ETag")?
            .to_str()
            .context("Remote queue returned an invalid ETag")?
            .to_string();
        let contents = response
            .bytes()
            .context("Failed to read remote queue response")?
            .to_vec();
        Ok(RemoteSnapshot { contents, etag })
    }

    fn put_file(&self, queue_id: &str, etag: &str, contents: &[u8]) -> Result<ReplaceResult> {
        let response = self
            .client
            .put(self.file_endpoint(queue_id))
            .bearer_auth(&self.token)
            .header(reqwest::header::IF_MATCH, etag)
            .header(reqwest::header::CONTENT_TYPE, "application/x-ndjson")
            .body(contents.to_vec())
            .send()
            .context("Failed to upload remote queue")?;
        if response.status() == reqwest::StatusCode::PRECONDITION_FAILED {
            return Ok(ReplaceResult::Conflict);
        }
        ensure_success(&response, "upload remote queue")?;
        let etag = response
            .headers()
            .get(reqwest::header::ETAG)
            .context("Remote queue upload response omitted its ETag")?
            .to_str()
            .context("Remote queue returned an invalid ETag")?
            .to_string();
        Ok(ReplaceResult::Stored(etag))
    }

    pub fn server(&self) -> &str {
        &self.server
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}{path}", self.server)
    }

    fn file_endpoint(&self, queue_id: &str) -> String {
        self.endpoint(&format!("/api/v1/queues/{queue_id}/issues.jsonl"))
    }

    fn decode_json<T: serde::de::DeserializeOwned>(
        &self,
        response: reqwest::blocking::Response,
        operation: &str,
    ) -> Result<T> {
        ensure_success(&response, operation)?;
        response.json::<T>().with_context(|| {
            format!("Server returned an invalid response while attempting to {operation}")
        })
    }
}

enum ReplaceResult {
    Stored(String),
    Conflict,
}

pub fn resolve_remote_config(
    explicit_queue: Option<&str>,
    explicit_server: Option<&str>,
) -> Result<Option<(RemoteConfig, PathBuf)>> {
    let env_queue = std::env::var("SQ_REMOTE_QUEUE").ok();
    if let Some(queue_id) = explicit_queue.or(env_queue.as_deref()) {
        let server = explicit_server
            .map(str::to_string)
            .or_else(|| std::env::var("SQ_REMOTE_SERVER").ok())
            .unwrap_or_else(|| DEFAULT_SERVER.to_string());
        let cwd = std::env::current_dir()?;
        return Ok(Some((
            RemoteConfig {
                server: normalize_server(&server)?,
                queue_id: queue_id.to_string(),
            },
            cwd.join(".sift").join("conflicts"),
        )));
    }

    if let Some(path) = find_remote_config()? {
        let contents = fs::read(&path)
            .with_context(|| format!("Failed to read remote config: {}", path.display()))?;
        let mut config: RemoteConfig = serde_json::from_slice(&contents)
            .with_context(|| format!("Invalid remote config: {}", path.display()))?;
        if let Some(server) = explicit_server {
            config.server = server.to_string();
        }
        config.server = normalize_server(&config.server)?;
        let conflict_dir = path.parent().unwrap_or(Path::new(".")).join("conflicts");
        return Ok(Some((config, conflict_dir)));
    }

    Ok(None)
}

pub fn write_remote_config(config: &RemoteConfig) -> Result<PathBuf> {
    let path = std::env::current_dir()?.join(".sift").join("remote.json");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, serde_json::to_vec_pretty(config)?)?;
    Ok(path)
}

fn find_remote_config() -> Result<Option<PathBuf>> {
    let mut current = std::env::current_dir()?;
    loop {
        let candidate = current.join(".sift").join("remote.json");
        if candidate.is_file() {
            return Ok(Some(candidate));
        }
        match current.parent() {
            Some(parent) => current = parent.to_path_buf(),
            None => return Ok(None),
        }
    }
}

fn save_conflict(dir: &Path, attempted: &[u8], latest: &[u8]) -> Result<(PathBuf, PathBuf)> {
    fs::create_dir_all(dir)?;
    let timestamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ");
    let attempted_path = dir.join(format!("{timestamp}-attempted.jsonl"));
    let latest_path = dir.join(format!("{timestamp}-latest.jsonl"));
    fs::write(&attempted_path, attempted)?;
    fs::write(&latest_path, latest)?;
    Ok((attempted_path, latest_path))
}

fn ensure_success(response: &reqwest::blocking::Response, operation: &str) -> Result<()> {
    if response.status().is_success() {
        return Ok(());
    }
    match response.status() {
        reqwest::StatusCode::UNAUTHORIZED => {
            anyhow::bail!("Authentication failed while attempting to {operation}")
        }
        reqwest::StatusCode::FORBIDDEN => {
            anyhow::bail!("Permission denied while attempting to {operation}")
        }
        reqwest::StatusCode::NOT_FOUND => anyhow::bail!("Remote queue not found"),
        status => anyhow::bail!("Server returned {status} while attempting to {operation}"),
    }
}
