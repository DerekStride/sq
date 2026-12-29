use super::OperationError;
use super::{now_iso8601, Item, NewItem, Queue, UpdateAttrs};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use std::{
    collections::HashSet,
    path::PathBuf,
    time::{Duration, Instant},
};

pub struct Sqlite(pub(super) PathBuf);

// Blockers may be missing or removed. Only the dependent owns the edge.
const SCHEMA: &str = r#"
CREATE TABLE sq_tasks (
 id TEXT PRIMARY KEY NOT NULL, title TEXT, description TEXT,
 status TEXT NOT NULL CHECK(status IN ('pending','in_progress','closed')),
 priority INTEGER CHECK(priority BETWEEN 0 AND 4),
 sources TEXT NOT NULL, metadata TEXT NOT NULL, errors TEXT NOT NULL,
 created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE TABLE sq_dependencies (
 task TEXT NOT NULL REFERENCES sq_tasks(id) ON DELETE CASCADE,
 position INTEGER NOT NULL, blocker TEXT NOT NULL,
 PRIMARY KEY(task,position)
);
CREATE VIEW sq_queue_items AS
 SELECT t.rowid AS sequence,t.*,
 CASE WHEN status='pending' AND EXISTS (
 SELECT 1 FROM sq_dependencies d JOIN sq_tasks b ON b.id=d.blocker
 WHERE d.task=t.id AND b.status!='closed'
 ) THEN 'blocked' ELSE status END AS display_status,
 (SELECT json_group_array(blocker ORDER BY position) FROM sq_dependencies WHERE task=t.id) AS blocked_by
 FROM sq_tasks t;
"#;

const APPLICATION_ID: i64 = 0x4147544C;
const TIMEOUT: Duration = Duration::from_secs(15);
const VERSIONS: &str = "CREATE TABLE IF NOT EXISTS agent_tools_schema_versions (
    tool TEXT PRIMARY KEY NOT NULL,
    version INTEGER NOT NULL CHECK (version >= 1)
);";

// BEGIN IMMEDIATE can allocate the first page before the file is written.
fn has_objects(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| {
        r.get(0)
    })
}

// Run inside the same snapshot as the operation. This also detects a schema
// upgrade by another SQ process between setup and a subsequent write.
fn initialized(db: &Connection, path: &std::path::Path) -> Result<bool> {
    let app: i64 = db.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    let global: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if app == 0 && global == 0 && path.metadata()?.len() == 0 && !has_objects(db)? {
        return Ok(false);
    }
    if app != APPLICATION_ID || global != 0 {
        bail!("Not an agent-tools database (application_id {app:#x}, user_version {global}). Use a new file or deliberately export and import existing data");
    }
    let versions_exist: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema
          WHERE type='table' AND name='agent_tools_schema_versions')",
        [],
        |r| r.get(0),
    )?;
    if !versions_exist {
        return Ok(false);
    }
    let version: Option<i64> = db
        .query_row(
            "SELECT version FROM agent_tools_schema_versions WHERE tool='sq'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    match version {
        Some(1) => Ok(true),
        None => Ok(false),
        Some(v) => {
            bail!("Unsupported SQ schema version {v}. Use a compatible SQ release or a new file")
        }
    }
}

fn prepare(db: &mut Connection, path: &std::path::Path) -> Result<()> {
    // A deferred snapshot keeps ordinary WAL readers independent of writers.
    let read = db.transaction()?;
    let ready = initialized(&read, path)?;
    read.commit()?;
    if !ready {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !initialized(&tx, path)? {
            if tx.pragma_query_value(None, "application_id", |r| r.get::<_, i64>(0))? == 0 {
                tx.pragma_update(None, "application_id", APPLICATION_ID)?;
            }
            tx.execute_batch(VERSIONS)?;
            tx.execute_batch(SCHEMA)?;
            tx.execute(
                "INSERT INTO agent_tools_schema_versions(tool,version) VALUES ('sq',1)",
                [],
            )?;
        }
        tx.commit()?;
    }
    // SQLite needs an exclusive lock for the first mode switch and can return
    // BUSY immediately on a lock upgrade, bypassing its busy handler.
    let start = Instant::now();
    loop {
        match db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0)) {
            Ok(mode) if mode.eq_ignore_ascii_case("wal") => return Ok(()),
            Ok(mode) => bail!("SQLite WAL is required, got {mode}"),
            Err(err)
                if err.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)
                    && start.elapsed() < TIMEOUT =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(err) => return Err(err.into()),
        }
    }
}

impl Sqlite {
    fn exists(&self) -> Result<bool> {
        match self.0.symlink_metadata() {
            Ok(meta) if meta.is_symlink() => bail!(
                "SQLite filename must not be a symlink: {}",
                self.0.display()
            ),
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    fn transaction<T>(&self, write: bool, op: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.exists()?;
        let filename = self.0.file_name().context("Expected a SQLite filename")?;
        let parent = self
            .0
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        if write {
            std::fs::create_dir_all(parent)?;
            flags |= OpenFlags::SQLITE_OPEN_CREATE;
        }
        // Resolve only ancestors (e.g. macOS /var). NOFOLLOW protects the
        // actual open even if the final component changes after the check.
        let path = parent.canonicalize()?.join(filename);
        let mut conn = Connection::open_with_flags(&path, flags)
            .with_context(|| format!("Opening {}", path.display()))?;
        conn.busy_timeout(TIMEOUT)?;
        conn.execute_batch("PRAGMA foreign_keys=ON")?;
        prepare(&mut conn, &path).map_err(|e| anyhow::anyhow!("{}: {e:#}", self.0.display()))?;
        let behavior = if write {
            TransactionBehavior::Immediate
        } else {
            TransactionBehavior::Deferred
        };
        let tx = conn.transaction_with_behavior(behavior)?;
        anyhow::ensure!(initialized(&tx, &path)?, "Missing SQ schema");
        let result = op(&tx)?;
        tx.commit()?;
        Ok(result)
    }

    pub(super) fn add(&self, items: Vec<NewItem>) -> Result<Vec<Item>> {
        if items.is_empty() {
            bail!(OperationError::Invalid(
                "At least one item is required".into()
            ));
        }
        for item in &items {
            Queue::validate_new_item(item)?;
        }
        self.transaction(true, |db| {
            let ids = ids(db, "SELECT id FROM sq_tasks")?;
            let created = Queue::create_items(items, ids)?;
            for item in &created {
                save(db, item)?;
            }
            Ok(created)
        })
    }

    pub(super) fn open_ids(&self) -> Result<HashSet<String>> {
        self.transaction(false, |db| {
            ids(db, "SELECT id FROM sq_tasks WHERE status!='closed'")
        })
    }

    pub(super) fn list(&self, ready: bool) -> Result<Vec<Item>> {
        if !self.exists()? {
            return Ok(vec![]);
        }
        self.transaction(false, |db| select(db, None, true, ready))
    }

    pub(super) fn find(&self, id: &str, display: bool) -> Result<Option<Item>> {
        if !self.exists()? {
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
                if claim
                    && db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM sq_tasks WHERE id=?)",
                        [&expected.id],
                        |r| r.get::<_, bool>(0),
                    )?
                {
                    bail!(OperationError::NotReady);
                }
                return Ok(None);
            };
            if &item != expected {
                bail!(OperationError::Changed);
            }
            Queue::apply_update(&mut item, attrs)?;
            item.check_size(Some(expected))?;
            if &item != expected {
                item.updated_at = now_iso8601();
                save(db, &item)?;
            }
            Ok(Some(item))
        })
    }

    pub(super) fn remove(&self, id: &str) -> Result<Option<Item>> {
        if !self.exists()? {
            return Ok(None);
        }
        self.transaction(true, |db| {
            let item = select(db, Some(id), false, false)?.pop();
            db.execute("DELETE FROM sq_tasks WHERE id=?1", [id])?;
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
        "SELECT * FROM sq_queue_items WHERE (?1 IS NULL OR id=?1)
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
        "INSERT INTO sq_tasks(id,title,description,status,priority,sources,metadata,errors,created_at,updated_at)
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
    db.execute("DELETE FROM sq_dependencies WHERE task=?", [&item.id])?;
    for (position, blocker) in item.blocked_by.iter().enumerate() {
        db.execute(
            "INSERT INTO sq_dependencies(task,position,blocker) VALUES(?,?,?)",
            params![item.id, position, blocker],
        )?;
    }
    Ok(())
}
