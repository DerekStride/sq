// Each integration target supplies its own backend. Never change process-wide
// environment variables: the Rust test runner executes these specs concurrently.
use crate::BACKEND;
use std::path::Path;

mod claims;
mod cli;
mod queue;
pub(crate) mod remote;

fn assert_storage(base: &Path, populated: bool) {
    let mut db = base.as_os_str().to_owned();
    db.push(".sqlite3");
    let db = Path::new(&db);
    assert_eq!(
        base.exists(),
        populated && BACKEND == "filesystem",
        "{}",
        base.display()
    );
    assert_eq!(
        db.exists(),
        populated && BACKEND == "sqlite",
        "{}",
        db.display()
    );
    if populated && BACKEND != "http" {
        if BACKEND == "sqlite" {
            assert!(std::fs::read(db).unwrap().starts_with(b"SQLite format 3\0"));
        } else {
            let jsonl = std::fs::read_to_string(base).unwrap();
            serde_json::from_str::<sift_queue::queue::Item>(jsonl.lines().next().unwrap()).unwrap();
        }
    }
}
