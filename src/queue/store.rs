use super::{sqlite::Sqlite, Item, NewItem, Queue, UpdateAttrs};
use crate::{Backend, Cli};
use anyhow::Result;
use clap::ValueEnum;

pub enum Store {
    Filesystem(Queue),
    Sqlite(Sqlite),
}

impl Store {
    pub fn resolve(cli: &Cli) -> Result<Self> {
        let backend = match cli.backend {
            Some(b) => b,
            None => match std::env::var("SQ_BACKEND") {
                Ok(s) => Backend::from_str(&s, false).map_err(|_| {
                    anyhow::anyhow!("Invalid SQ_BACKEND: expected filesystem, sqlite or http")
                })?,
                Err(std::env::VarError::NotPresent) => Backend::Filesystem,
                Err(e) => return Err(e.into()),
            },
        };
        if matches!(backend, Backend::Http) {
            anyhow::bail!("HTTP backend not implemented");
        }
        let sqlite = matches!(backend, Backend::Sqlite);
        let path = crate::queue_path::resolve_path(cli.queue.as_ref(), cli.global, sqlite)?;
        Ok(if sqlite {
            Self::Sqlite(Sqlite(path))
        } else {
            Self::Filesystem(Queue::new(path))
        })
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
