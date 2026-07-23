use crate::{AuthArgs, AuthCommands, AuthLoginArgs, AuthStatusArgs};
use anyhow::{Context, Result};
use reqwest::blocking::Client;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

const DEFAULT_SERVER: &str = "https://sq.stride.host";
const KEYRING_SERVICE: &str = "sq";
const CLIENT_ID: &str = "sq-cli";
const DEVICE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";

pub fn execute(args: &AuthArgs) -> Result<i32> {
    match &args.command {
        AuthCommands::Login(args) => login(args),
        AuthCommands::Status(args) => status(args),
    }
}

fn login(args: &AuthLoginArgs) -> Result<i32> {
    let server = normalize_server(args.server.as_deref().unwrap_or(DEFAULT_SERVER))?;
    let client = auth_client()?;
    let authorization = start_device_authorization(&client, &server)?;

    println!("Authenticate sq by visiting:");
    println!("  {}", authorization.verification_uri);
    println!();
    println!("Enter code:");
    println!("  {}", authorization.user_code);

    if !args.no_browser {
        if let Err(error) = webbrowser::open(&authorization.verification_uri_complete) {
            eprintln!("Warning: Could not open a browser: {error}");
        }
    }

    eprintln!("Waiting for authorization...");
    let token = wait_for_token(&client, &server, &authorization)?;
    let user = current_user(&client, &server, &token.access_token)?;
    let credential_store = credentials()?;
    credential_store.set(&server, &token.access_token)?;

    println!("Authenticated as {}.", user.login);
    eprintln!("{}", credential_store.saved_message());
    Ok(0)
}

fn status(args: &AuthStatusArgs) -> Result<i32> {
    let server = normalize_server(args.server.as_deref().unwrap_or(DEFAULT_SERVER))?;
    let token = match token_for_server(&server)? {
        Some(token) => token,
        None => {
            eprintln!("Not authenticated with {server}.");
            eprintln!("Run `sq auth login --server {server}`.");
            return Ok(1);
        }
    };

    let client = auth_client()?;
    match current_user(&client, &server, &token) {
        Ok(user) => {
            println!("Server:  {server}");
            println!("User:    {}", user.login);
            Ok(0)
        }
        Err(error) => {
            eprintln!("Authentication failed for {server}: {error}");
            Ok(1)
        }
    }
}

fn auth_client() -> Result<Client> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("sq/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("Failed to initialize HTTP client")
}

fn start_device_authorization(client: &Client, server: &str) -> Result<DeviceAuthorization> {
    let response = client
        .post(endpoint(server, "/oauth/device/code"))
        .form(&[
            ("client_id", CLIENT_ID),
            ("scope", "queue:read queue:write"),
        ])
        .send()
        .with_context(|| format!("Failed to connect to {server}"))?;

    if !response.status().is_success() {
        anyhow::bail!("Server rejected login: {}", response.status());
    }

    response
        .json::<DeviceAuthorization>()
        .context("Server returned an invalid device authorization response")
}

fn wait_for_token(
    client: &Client,
    server: &str,
    authorization: &DeviceAuthorization,
) -> Result<TokenResponse> {
    let deadline = Instant::now() + Duration::from_secs(authorization.expires_in);
    let mut interval = Duration::from_secs(authorization.interval.unwrap_or(5));

    loop {
        if Instant::now() + interval >= deadline {
            anyhow::bail!("Login expired. Run `sq auth login` again.");
        }
        thread::sleep(interval);

        let response = match client
            .post(endpoint(server, "/oauth/token"))
            .form(&[
                ("client_id", CLIENT_ID),
                ("grant_type", DEVICE_GRANT_TYPE),
                ("device_code", authorization.device_code.as_str()),
            ])
            .send()
        {
            Ok(response) => response,
            Err(error) if error.is_timeout() || error.is_connect() => {
                interval = (interval * 2).min(Duration::from_secs(30));
                continue;
            }
            Err(error) => return Err(error).context("Failed while waiting for authorization"),
        };

        if response.status().is_success() {
            return response
                .json::<TokenResponse>()
                .context("Server returned an invalid token response");
        }

        let error = response
            .json::<OAuthError>()
            .context("Server returned an invalid authorization error")?;
        match error.error.as_str() {
            "authorization_pending" => {}
            "slow_down" => interval += Duration::from_secs(5),
            "access_denied" => anyhow::bail!("Login was denied."),
            "expired_token" => anyhow::bail!("Login expired. Run `sq auth login` again."),
            other => anyhow::bail!("Login failed: {other}"),
        }
    }
}

fn current_user(client: &Client, server: &str, token: &str) -> Result<CurrentUser> {
    let response = client
        .get(endpoint(server, "/api/v1/me"))
        .bearer_auth(token)
        .send()
        .with_context(|| format!("Failed to connect to {server}"))?;

    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        anyhow::bail!("credential is invalid or revoked");
    }
    if !response.status().is_success() {
        anyhow::bail!("server returned {}", response.status());
    }

    response
        .json::<CurrentUser>()
        .context("Server returned an invalid identity response")
}

pub(crate) fn normalize_server(input: &str) -> Result<String> {
    let mut url =
        reqwest::Url::parse(input).with_context(|| format!("Invalid server URL: {input}"))?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "::1"));
    if url.scheme() != "https" && !(url.scheme() == "http" && local) {
        anyhow::bail!("Server URL must use HTTPS (HTTP is allowed only for localhost)");
    }
    if url.host_str().is_none() {
        anyhow::bail!("Server URL must include a host");
    }
    url.set_path("");
    url.set_query(None);
    url.set_fragment(None);
    Ok(url.as_str().trim_end_matches('/').to_string())
}

fn endpoint(server: &str, path: &str) -> String {
    format!("{server}{path}")
}

#[derive(Deserialize)]
struct DeviceAuthorization {
    device_code: String,
    user_code: String,
    verification_uri: String,
    verification_uri_complete: String,
    expires_in: u64,
    interval: Option<u64>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
}

#[derive(Deserialize)]
struct OAuthError {
    error: String,
}

#[derive(Deserialize)]
struct CurrentUser {
    login: String,
}

enum CredentialStore {
    Keyring,
    File(PathBuf),
}

impl CredentialStore {
    fn saved_message(&self) -> String {
        match self {
            Self::Keyring => "Credentials stored in your system keychain.".to_string(),
            Self::File(path) => format!("Credentials stored in {}.", path.display()),
        }
    }

    fn get(&self, server: &str) -> Result<Option<String>> {
        match self {
            Self::Keyring => {
                let entry = keyring::Entry::new(KEYRING_SERVICE, server)
                    .context("Failed to open the system keychain")?;
                match entry.get_password() {
                    Ok(token) => Ok(Some(token)),
                    Err(keyring::Error::NoEntry) => Ok(None),
                    Err(error) => Err(error).context("Failed to read from the system keychain"),
                }
            }
            Self::File(path) => Ok(read_credentials_file(path)?.get(server).cloned()),
        }
    }

    fn set(&self, server: &str, token: &str) -> Result<()> {
        match self {
            Self::Keyring => keyring::Entry::new(KEYRING_SERVICE, server)
                .context("Failed to open the system keychain")?
                .set_password(token)
                .context("Failed to store credentials in the system keychain"),
            Self::File(path) => {
                let mut values = read_credentials_file(path)?;
                values.insert(server.to_string(), token.to_string());
                write_credentials_file(path, &values)
            }
        }
    }
}

fn credentials() -> Result<CredentialStore> {
    match std::env::var_os("SQ_CREDENTIALS_FILE") {
        Some(path) => Ok(CredentialStore::File(PathBuf::from(path))),
        None => Ok(CredentialStore::Keyring),
    }
}

pub(crate) fn token_for_server(server: &str) -> Result<Option<String>> {
    match std::env::var("SQ_TOKEN") {
        Ok(token) if !token.trim().is_empty() => Ok(Some(token)),
        _ => credentials()?.get(server),
    }
}

fn read_credentials_file(path: &Path) -> Result<BTreeMap<String, String>> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let contents = fs::read(path)
        .with_context(|| format!("Failed to read credentials file: {}", path.display()))?;
    serde_json::from_slice(&contents)
        .with_context(|| format!("Invalid credentials file: {}", path.display()))
}

fn write_credentials_file(path: &Path, values: &BTreeMap<String, String>) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let contents = serde_json::to_vec_pretty(values)?;
    fs::write(path, contents)
        .with_context(|| format!("Failed to write credentials file: {}", path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::normalize_server;

    #[test]
    fn normalizes_server_origin() {
        assert_eq!(
            normalize_server("https://sq.stride.host/path?query=1").unwrap(),
            "https://sq.stride.host"
        );
        assert_eq!(
            normalize_server("http://localhost:8787/").unwrap(),
            "http://localhost:8787"
        );
    }

    #[test]
    fn rejects_insecure_remote_server() {
        assert!(normalize_server("http://sq.stride.host").is_err());
    }
}
