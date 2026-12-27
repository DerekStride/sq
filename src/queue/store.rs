use super::{http, OperationError};
use super::{sqlite::Sqlite, Item, NewItem, Queue, UpdateAttrs};
use crate::{Backend, Cli};
use anyhow::Result;
use clap::ValueEnum;

pub enum Store {
    Filesystem(Queue),
    Sqlite(Sqlite),
    Http(http::Client),
}

enum Settings {
    Filesystem,
    Sqlite(Option<std::path::PathBuf>),
    Http(http::Client),
}

impl Store {
    fn settings(cli: &Cli) -> Result<Settings> {
        let config = crate::config::Config::load()?;
        let backend = match cli.backend {
            Some(b) => b,
            None => match std::env::var("SQ_BACKEND") {
                Ok(s) => Backend::from_str(&s, false).map_err(|_| {
                    anyhow::anyhow!("Invalid SQ_BACKEND: expected filesystem, sqlite or http")
                })?,
                Err(std::env::VarError::NotPresent) => {
                    config.backend.unwrap_or(Backend::Filesystem)
                }
                Err(e) => return Err(e.into()),
            },
        };
        match backend {
            Backend::Filesystem => Ok(Settings::Filesystem),
            Backend::Sqlite => Ok(Settings::Sqlite(config.sqlite.path)),
            Backend::Http => {
                anyhow::ensure!(
                    !(cli.queue.is_some() && cli.global),
                    "--queue cannot be used with --global"
                );
                let url = cli
                    .http_url
                    .clone()
                    .or_else(|| {
                        std::env::var_os("SQ_HTTP_URL").map(|v| v.into_string().unwrap_or_default())
                    })
                    .or(config.http.url)
                    .ok_or_else(|| {
                        anyhow::anyhow!("HTTP backend requires --http-url, SQ_HTTP_URL or http.url")
                    })?;
                Ok(Settings::Http(http::Client::new(&url)?))
            }
        }
    }

    /// Validate the selected backend without requiring a queue for sq prime.
    pub fn validate_backend(cli: &Cli) -> Result<()> {
        Self::settings(cli).map(|_| ())
    }

    pub fn resolve(cli: &Cli) -> Result<Self> {
        let configured = match Self::settings(cli)? {
            Settings::Http(client) => return Ok(Self::Http(client)),
            Settings::Filesystem => {
                let path = crate::queue_path::resolve_queue_path(cli.queue.as_ref(), cli.global)?;
                return Ok(Self::Filesystem(Queue::new(path)));
            }
            Settings::Sqlite(path) => path,
        };
        let explicit = cli
            .sqlite_path
            .clone()
            .or_else(|| std::env::var_os("SQ_SQLITE_PATH").map(Into::into))
            .or(configured);
        let path = match explicit {
            Some(path) => {
                anyhow::ensure!(
                    !path.as_os_str().is_empty(),
                    "SQLite path must not be empty"
                );
                if path.is_absolute() {
                    path
                } else {
                    std::env::current_dir()?.join(path)
                }
            }
            None => crate::queue_path::resolve_sqlite_path(cli.queue.as_ref(), cli.global)?,
        };
        Ok(Self::sqlite(path))
    }

    /// Select an exact database file without consulting CLI configuration.
    pub fn sqlite(path: std::path::PathBuf) -> Self {
        Self::Sqlite(Sqlite(path))
    }

    pub fn push_many_with_description(&self, items: Vec<NewItem>) -> Result<Vec<Item>> {
        match self {
            Self::Filesystem(q) => q.push_many_with_description(items),
            Self::Sqlite(q) => q.add(items),
            Self::Http(c) => c.post(http::ADD, http::Add { items }),
        }
    }

    pub fn find(&self, id: &str) -> Result<Option<Item>> {
        match self {
            Self::Filesystem(q) => Ok(q.find(id)),
            Self::Sqlite(q) => q.find(id, false),
            Self::Http(c) => c.post(
                http::FIND,
                http::Find {
                    id: id.into(),
                    display: false,
                },
            ),
        }
    }

    pub fn find_with_computed_status(&self, id: &str) -> Result<Option<Item>> {
        match self {
            Self::Filesystem(q) => Ok(q.find_with_computed_status(id)),
            Self::Sqlite(q) => q.find(id, true),
            Self::Http(c) => c.post(
                http::FIND,
                http::Find {
                    id: id.into(),
                    display: true,
                },
            ),
        }
    }

    pub fn all_with_computed_status(&self) -> Result<Vec<Item>> {
        match self {
            Self::Filesystem(q) => Ok(q.all_with_computed_status()),
            Self::Sqlite(q) => q.list(false),
            Self::Http(c) => c.post(http::LIST, http::List { ready: false }),
        }
    }

    pub fn ready(&self) -> Result<Vec<Item>> {
        match self {
            Self::Filesystem(q) => Ok(q.ready()),
            Self::Sqlite(q) => q.list(true),
            Self::Http(c) => c.post(http::LIST, http::List { ready: true }),
        }
    }

    pub fn items_with_computed_status(&self, items: Vec<Item>) -> Result<Vec<Item>> {
        let ids = match self {
            Self::Filesystem(q) => q.open_ids(),
            Self::Sqlite(q) => q.open_ids()?,
            Self::Http(c) => return c.post(http::DISPLAY, http::Display { items }),
        };
        Ok(items
            .into_iter()
            .map(|i| i.with_computed_status(Some(&ids)))
            .collect())
    }

    pub fn item_with_computed_status(&self, item: Item) -> Result<Item> {
        Ok(self.items_with_computed_status(vec![item])?.remove(0))
    }

    pub fn claim(&self, expected: &Item, attrs: UpdateAttrs) -> Result<Option<Item>> {
        anyhow::ensure!(
            attrs.status.is_none() && attrs.blocked_by.is_none(),
            OperationError::Invalid("Claim cannot change blockers or set status".into())
        );
        self.update_checked(expected, attrs, true)
    }

    pub fn update(&self, expected: &Item, attrs: UpdateAttrs) -> Result<Option<Item>> {
        self.update_checked(expected, attrs, false)
    }
    fn update_checked(
        &self,
        expected: &Item,
        mut attrs: UpdateAttrs,
        claim: bool,
    ) -> Result<Option<Item>> {
        if claim && !matches!(self, Self::Http(_)) {
            attrs.status = Some("in_progress".into());
        }
        match self {
            Self::Http(c) => c.post(
                if claim { http::CLAIM } else { http::UPDATE },
                http::Edit {
                    expected: expected.clone(),
                    attrs,
                },
            ),
            Self::Filesystem(q) => q.update_checked(&expected.id, attrs, Some(expected), claim),
            Self::Sqlite(q) => q.update(expected, attrs, claim),
        }
    }

    pub fn remove(&self, id: &str) -> Result<Option<Item>> {
        match self {
            Self::Filesystem(q) => q.remove(id),
            Self::Sqlite(q) => q.remove(id),
            Self::Http(c) => c.post(http::REMOVE, http::Remove { id: id.into() }),
        }
    }
}
