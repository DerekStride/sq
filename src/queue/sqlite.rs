use super::{now_iso8601, Item, NewItem, Queue, UpdateAttrs};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OpenFlags, TransactionBehavior};
use std::{collections::HashSet, path::PathBuf};

pub struct Sqlite(pub(super) PathBuf);

// Blockers may be missing or removed. Only the dependent owns the edge.
const SCHEMA: &str = r#"
CREATE TABLE tasks (
 id TEXT PRIMARY KEY NOT NULL, title TEXT, description TEXT,
 status TEXT NOT NULL CHECK(status IN ('pending','in_progress','closed')),
 priority INTEGER CHECK(priority BETWEEN 0 AND 4),
 sources TEXT NOT NULL, metadata TEXT NOT NULL, errors TEXT NOT NULL,
 created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE TABLE dependencies (
 task TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
 position INTEGER NOT NULL, blocker TEXT NOT NULL,
 PRIMARY KEY(task,position)
);
CREATE VIEW queue_items AS
 SELECT t.rowid AS sequence,t.*,
 CASE WHEN status='pending' AND EXISTS (
 SELECT 1 FROM dependencies d JOIN tasks b ON b.id=d.blocker
 WHERE d.task=t.id AND b.status!='closed'
 ) THEN 'blocked' ELSE status END AS display_status,
 (SELECT json_group_array(blocker ORDER BY position) FROM dependencies WHERE task=t.id) AS blocked_by
 FROM tasks t;
PRAGMA application_id=0x53515131;
PRAGMA user_version=1;
"#;

impl Sqlite {
    fn transaction<T>(&self, write: bool, op: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        // Treat queue paths literally, including names beginning with "file:".
        let flags = if write {
            if let Some(parent) = self.0.parent() {
                std::fs::create_dir_all(parent)?;
            }
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        };
        let mut conn = Connection::open_with_flags(&self.0, flags)
            .with_context(|| format!("Opening {}", self.0.display()))?;
        conn.execute_batch("PRAGMA foreign_keys=ON")?;
        let behavior = if write {
            TransactionBehavior::Immediate
        } else {
            TransactionBehavior::Deferred
        };
        let tx = conn.transaction_with_behavior(behavior)?;
        let app: i64 = tx.query_row("PRAGMA application_id", [], |r| r.get(0))?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        match (app, version) {
            (0, 0)
                if write
                    && !tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM sqlite_schema)",
                        [],
                        |r| r.get::<_, bool>(0),
                    )? =>
            {
                tx.execute_batch(SCHEMA)?
            }
            (0x53515131, 1) => (),
            _ => bail!(
                "Unrecognized or unsupported SQ database {} (version {version})",
                self.0.display()
            ),
        }
        let result = op(&tx)?;
        tx.commit()?;
        Ok(result)
    }

    pub(super) fn add(&self, items: Vec<NewItem>) -> Result<Vec<Item>> {
        if items.is_empty() {
            bail!("At least one item is required");
        }
        for item in &items {
            Queue::validate_new_item(item)?;
        }
        self.transaction(true, |db| {
            let ids = ids(db, "SELECT id FROM tasks")?;
            let created = Queue::create_items(items, ids);
            for item in &created {
                save(db, item)?;
            }
            Ok(created)
        })
    }

    pub(super) fn open_ids(&self) -> Result<HashSet<String>> {
        self.transaction(false, |db| {
            ids(db, "SELECT id FROM tasks WHERE status!='closed'")
        })
    }

    pub(super) fn list(&self, ready: bool) -> Result<Vec<Item>> {
        if !self.0.try_exists()? {
            return Ok(vec![]);
        }
        self.transaction(false, |db| select(db, None, true, ready))
    }

    pub(super) fn find(&self, id: &str, display: bool) -> Result<Option<Item>> {
        if !self.0.try_exists()? {
            return Ok(None);
        }
        self.transaction(false, |db| Ok(select(db, Some(id), display, false)?.pop()))
    }

    pub(super) fn update(
        &self,
        expected: &Item,
        attrs: UpdateAttrs,
        claim: bool,
    ) -> Result<Option<Item>> {
        self.transaction(true, |db| {
            let Some(mut item) = select(db, Some(&expected.id), false, claim)?.pop() else {
                if claim {
                    bail!("Item is not ready to claim");
                }
                return Ok(None);
            };
            if &item != expected {
                bail!("Item changed concurrently, retry edit");
            }
            Queue::apply_update(&mut item, attrs)?;
            if &item != expected {
                item.updated_at = now_iso8601();
                save(db, &item)?;
            }
            Ok(Some(item))
        })
    }

    pub(super) fn remove(&self, id: &str) -> Result<Option<Item>> {
        if !self.0.try_exists()? {
            return Ok(None);
        }
        self.transaction(true, |db| {
            let item = select(db, Some(id), false, false)?.pop();
            db.execute("DELETE FROM tasks WHERE id=?1", [id])?;
            Ok(item)
        })
    }
}

fn ids(db: &Connection, sql: &str) -> Result<HashSet<String>> {
    let mut stmt = db.prepare(sql)?;
    let rows = stmt.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn select(db: &Connection, id: Option<&str>, display: bool, ready: bool) -> Result<Vec<Item>> {
    let mut stmt = db.prepare(
        "SELECT * FROM queue_items WHERE (?1 IS NULL OR id=?1)
AND (NOT ?2 OR display_status='pending') ORDER BY sequence",
    )?;
    let mut rows = stmt.query(params![id, ready])?;
    let mut items = vec![];
    while let Some(row) = rows.next()? {
        items.push(Item {
            id: row.get("id")?,
            title: row.get("title")?,
            description: row.get("description")?,
            status: row.get(if display { "display_status" } else { "status" })?,
            priority: row.get("priority")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            sources: serde_json::from_str(&row.get::<_, String>("sources")?)?,
            metadata: serde_json::from_str(&row.get::<_, String>("metadata")?)?,
            errors: serde_json::from_str(&row.get::<_, String>("errors")?)?,
            blocked_by: serde_json::from_str(&row.get::<_, String>("blocked_by")?)?,
        });
    }
    Ok(items)
}

fn save(db: &Connection, item: &Item) -> Result<()> {
    db.execute(
        "INSERT INTO tasks(id,title,description,status,priority,sources,metadata,errors,created_at,updated_at)
         VALUES(?,?,?,?,?,?,?,?,?,?)
         ON CONFLICT(id) DO UPDATE SET
             title=excluded.title, description=excluded.description, status=excluded.status,
             priority=excluded.priority, sources=excluded.sources, metadata=excluded.metadata,
             updated_at=excluded.updated_at",
        params![
            item.id, item.title, item.description, item.status, item.priority,
            serde_json::to_string(&item.sources)?, item.metadata.to_string(),
            serde_json::to_string(&item.errors)?, item.created_at, item.updated_at
        ],
    )?;
    db.execute("DELETE FROM dependencies WHERE task=?", [&item.id])?;
    for (position, blocker) in item.blocked_by.iter().enumerate() {
        db.execute(
            "INSERT INTO dependencies(task,position,blocker) VALUES(?,?,?)",
            params![item.id, position, blocker],
        )?;
    }
    Ok(())
}
