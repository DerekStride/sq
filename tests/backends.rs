use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};
use tempfile::tempdir;

fn sq(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_sq"));
    c.current_dir(dir)
        .env_remove("SQ_QUEUE_PATH")
        .env_remove("SQ_BACKEND");
    c
}
fn run(c: &mut Command, args: &[&str]) -> String {
    let out = c.args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().into()
}

#[test]
fn dependency_lifecycle_and_competing_claims() {
    for backend in ["filesystem", "sqlite"] {
        let dir = tempdir().unwrap();
        let command = || {
            let mut c = sq(dir.path());
            c.args(["--backend", backend]);
            c
        };
        let first = run(&mut command(), &["add", "--title", "first"]);
        let second = run(
            &mut command(),
            &[
                "add",
                "--title",
                "second",
                "--blocked-by",
                &format!("missing,{first}"),
            ],
        );
        let show = || {
            serde_json::from_str::<Value>(&run(&mut command(), &["show", &second, "--json"]))
                .unwrap()
        };
        assert_eq!(show()["status"], "blocked");
        assert!(!command()
            .args(["edit", &second, "--claim"])
            .output()
            .unwrap()
            .status
            .success());
        let children: Vec<_> = (0..8)
            .map(|_| {
                command()
                    .args(["edit", &first, "--claim"])
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .unwrap()
            })
            .collect();
        let mut winners = 0;
        for child in children {
            let out = child.wait_with_output().unwrap();
            if out.status.success() {
                winners += 1;
            } else {
                let err = String::from_utf8_lossy(&out.stderr);
                assert!(
                    err.contains("not ready") || err.contains("changed concurrently"),
                    "{err}"
                );
            }
        }
        assert_eq!(winners, 1);
        assert_eq!(run(&mut command(), &["list", "--ready", "--json"]), "[]");
        run(&mut command(), &["close", &first]);
        let ready: Value =
            serde_json::from_str(&run(&mut command(), &["list", "--ready", "--json"])).unwrap();
        assert_eq!(ready[0]["id"], second);
        run(
            &mut command(),
            &[
                "edit",
                &second,
                "--claim",
                "--merge-metadata",
                r#"{"run":"abc"}"#,
            ],
        );
        assert_eq!(show()["metadata"]["run"], "abc");
        assert_eq!(show()["status"], "in_progress");
        run(&mut command(), &["rm", &first]);
        assert_eq!(show()["blocked_by"], serde_json::json!(["missing", first]));
    }
}

#[test]
fn selection_discovery_and_isolation() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let sub = root.join("sub");
    fs::create_dir(&sub).unwrap();
    assert!(Command::new("git")
        .current_dir(root)
        .args(["init", "-q"])
        .status()
        .unwrap()
        .success());
    let http = sq(root)
        .args(["--backend", "http", "add", "--title", "test"])
        .output()
        .unwrap();
    assert!(!http.status.success());
    assert!(String::from_utf8_lossy(&http.stderr).contains("HTTP backend not implemented"));
    assert!(!root.join(".sift").exists());
    let id = run(
        sq(root).env("SQ_BACKEND", "sqlite"),
        &["add", "--title", "sql"],
    );
    assert!(root.join(".sift/issues.jsonl.sqlite3").is_file());
    assert!(!root.join(".sift/issues.jsonl").exists());
    run(&mut sq(&sub), &["show", &id, "--backend", "sqlite"]);
    run(
        sq(root).env("SQ_BACKEND", "sqlite"),
        &["--backend", "filesystem", "add", "--title", "json"],
    );
    let path = root.join(".sift/issues.jsonl");
    let bytes = fs::read(&path).unwrap();
    run(&mut sq(root), &["--backend", "sqlite", "close", &id]);
    assert_eq!(bytes, fs::read(path).unwrap());
    assert!(!run(&mut sq(root), &["list", "--all", "--json"]).contains("\"sql\""));
    run(
        sq(root)
            .env("XDG_DATA_HOME", root)
            .env("SQ_QUEUE_PATH", "other"),
        &["-g", "--backend", "sqlite", "add", "--title", "global"],
    );
    assert!(root.join("sq/issues.jsonl.sqlite3").is_file());
}

#[test]
fn failed_edge_write_rolls_back_task_edit() {
    let tmp = tempdir().unwrap();
    let command = || {
        let mut c = sq(tmp.path());
        c.args(["--backend", "sqlite", "-q", "local"]);
        c
    };
    let id = run(
        &mut command(),
        &["add", "--title", "before", "--blocked-by", "old"],
    );
    let db = rusqlite::Connection::open(tmp.path().join("local.sqlite3")).unwrap();
    db.execute_batch("CREATE TRIGGER reject_edge BEFORE INSERT ON dependencies BEGIN SELECT RAISE(ABORT,'reject'); END;").unwrap();
    let out = command()
        .args([
            "edit",
            &id,
            "--set-title",
            "after",
            "--set-blocked-by",
            "new",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("reject"));
    let item: Value = serde_json::from_str(&run(&mut command(), &["show", &id, "--json"])).unwrap();
    assert_eq!(item["title"], "before");
    assert_eq!(item["blocked_by"][0], "old");
}

#[test]
fn reject_unknown_storage_without_modifying_data() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("other.sqlite3");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE unrelated(value TEXT); INSERT INTO unrelated VALUES('mine');")
        .unwrap();
    drop(db);
    let before = fs::read(&path).unwrap();
    for (backend, queue) in [
        ("sqlite", "other"),
        ("filesystem", "other.sqlite3"),
        ("unknown", "other"),
    ] {
        let out = sq(tmp.path())
            .env("SQ_BACKEND", backend)
            .args(["-q", queue, "add", "--title", "test"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    assert!(!tmp.path().join("other").exists());
}
