//! SQ v1 JSON operations. Paths identify operations, never storage locations.
use super::{Item, NewItem, UpdateAttrs};
use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{io::BufReader, time::Duration};

pub const ADD: &str = "/v1/sq/add";
pub const FIND: &str = "/v1/sq/find";
pub const LIST: &str = "/v1/sq/list";
pub const DISPLAY: &str = "/v1/sq/display";
pub const UPDATE: &str = "/v1/sq/update";
pub const CLAIM: &str = "/v1/sq/claim";
pub const REMOVE: &str = "/v1/sq/remove";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Add {
    pub items: Vec<NewItem>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Find {
    pub id: String,
    pub display: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List {
    pub ready: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Display {
    pub items: Vec<Item>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub expected: Item,
    pub attrs: UpdateAttrs,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Remove {
    pub id: String,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Invalid,
    Conflict,
    Storage,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct Failure {
    pub kind: ErrorKind,
    pub message: String,
}

pub struct Client {
    base: String,
    agent: ureq::Agent,
}

impl Client {
    pub fn new(base: &str) -> Result<Self> {
        let base = base.trim_end_matches('/');
        let uri: ureq::http::Uri = base.parse().context("Invalid SQ HTTP URL")?;
        let host = uri.host().unwrap_or_default();
        let authority = uri.authority().map_or("", |a| a.as_str());
        ensure!(
            uri.scheme_str() == Some("http")
                && !host.is_empty()
                && !base.contains(['@', '?', '#'])
                && (authority == host || uri.port_u16().is_some()),
            "Expected an http://host[:port] SQ HTTP URL without credentials, query or fragment"
        );
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(30)))
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .into();
        Ok(Self {
            base: base.into(),
            agent,
        })
    }

    pub(super) fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        request: impl Serialize,
    ) -> Result<T> {
        let mut response = self.agent.post(format!("{}{path}", self.base))
            .send_json(request)
            .with_context(|| format!("SQ HTTP transport failure on {path}, outcome unknown. Check state before retrying"))?;
        let status = response.status();
        if status != 200 {
            let failure = response
                .body_mut()
                .read_json::<Failure>()
                .with_context(|| format!("SQ HTTP {status} on {path}: invalid error response"))?;
            anyhow::bail!("SQ HTTP {status} ({:?}): {}", failure.kind, failure.message);
        }
        if path == LIST {
            // Lists aggregate an entire workspace. Stream JSON from the trusted
            // service instead of inheriting ureq's per-response 10 MiB limit.
            let reader = BufReader::new(response.body_mut().as_reader());
            return serde_json::from_reader(reader)
                .with_context(|| format!("Invalid SQ HTTP response on {path}"));
        }
        response.body_mut().read_json().with_context(|| {
            format!(
                "Invalid SQ HTTP response on {path}, outcome unknown. Check state before retrying"
            )
        })
    }
}
