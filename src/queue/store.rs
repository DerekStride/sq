use super::{sqlite::Sqlite, Item, NewItem, Queue, UpdateAttrs};
use crate::{Backend, Cli};
use anyhow::Result;
use clap::ValueEnum;

pub enum Store {
    Filesystem(Queue),
    Sqlite(Sqlite),
}

impl Store {
    fn settings(cli: &Cli) -> Result<(Backend, crate::config::Config)> {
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
        if matches!(backend, Backend::Http) {
            anyhow::bail!("HTTP backend not implemented");
        }
        Ok((backend, config))
    }

    /// Validate the selected backend without requiring a queue for sq prime.
    pub fn validate_backend(cli: &Cli) -> Result<()> {
        Self::settings(cli).map(|_| ())
    }

    pub fn resolve(cli: &Cli) -> Result<Self> {
        let (backend, config) = Self::settings(cli)?;
        if matches!(backend, Backend::Filesystem) {
            let path = crate::queue_path::resolve_queue_path(cli.queue.as_ref(), cli.global)?;
            return Ok(Self::Filesystem(Queue::new(path)));
        }
        let explicit = cli
            .sqlite_path
            .clone()
            .or_else(|| std::env::var_os("SQ_SQLITE_PATH").map(Into::into))
            .or(config.sqlite.path);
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
        }
    }

    pub fn find(&self, id: &str) -> Result<Option<Item>> {
        match self {
            Self::Filesystem(q) => Ok(q.find(id)),
            Self::Sqlite(q) => q.find(id, false),
        }
    }

    pub fn find_with_computed_status(&self, id: &str) -> Result<Option<Item>> {
        match self {
            Self::Filesystem(q) => Ok(q.find_with_computed_status(id)),
            Self::Sqlite(q) => q.find(id, true),
        }
    }

    pub fn all_with_computed_status(&self) -> Result<Vec<Item>> {
        match self {
            Self::Filesystem(q) => Ok(q.all_with_computed_status()),
            Self::Sqlite(q) => q.list(false),
        }
    }

    pub fn ready(&self) -> Result<Vec<Item>> {
        match self {
            Self::Filesystem(q) => Ok(q.ready()),
            Self::Sqlite(q) => q.list(true),
        }
    }

    pub fn items_with_computed_status(&self, items: Vec<Item>) -> Result<Vec<Item>> {
        let ids = match self {
            Self::Filesystem(q) => q.open_ids(),
            Self::Sqlite(q) => q.open_ids()?,
        };
        Ok(items
            .into_iter()
            .map(|i| i.with_computed_status(Some(&ids)))
            .collect())
    }

    pub fn item_with_computed_status(&self, item: Item) -> Result<Item> {
        Ok(self.items_with_computed_status(vec![item])?.remove(0))
    }

    pub fn claim(&self, expected: &Item, mut attrs: UpdateAttrs) -> Result<Option<Item>> {
        anyhow::ensure!(
            attrs.status.is_none() && attrs.blocked_by.is_none(),
            "Claim cannot change blockers or set status"
        );
        attrs.status = Some("in_progress".into());
        self.update_checked(expected, attrs, true)
    }

    pub fn update(&self, expected: &Item, attrs: UpdateAttrs) -> Result<Option<Item>> {
        self.update_checked(expected, attrs, false)
    }
    fn update_checked(
        &self,
        expected: &Item,
        attrs: UpdateAttrs,
        claim: bool,
    ) -> Result<Option<Item>> {
        match self {
            Self::Filesystem(q) => q.update_checked(&expected.id, attrs, Some(expected), claim),
            Self::Sqlite(q) => q.update(expected, attrs, claim),
        }
    }

    pub fn remove(&self, id: &str) -> Result<Option<Item>> {
        match self {
            Self::Filesystem(q) => q.remove(id),
            Self::Sqlite(q) => q.remove(id),
        }
    }
}
