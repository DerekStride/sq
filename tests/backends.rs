mod support;
use serde_json::Value;
use std::{fs, process::Command};
use support::{run, sq};
use tempfile::tempdir;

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
    let data = root.join("data");
    let project = |dir: &std::path::Path| {
        let mut cmd = sq(dir);
        cmd.env("XDG_DATA_HOME", &data);
        cmd
    };
    let http = project(root)
        .args(["--backend", "http", "add", "--title", "test"])
        .output()
        .unwrap();
    assert!(!http.status.success());
    assert!(String::from_utf8_lossy(&http.stderr).contains("HTTP backend requires"));
    assert!(!root.join(".sift").exists());
    let id = run(
        project(root).env("SQ_BACKEND", "sqlite"),
        &["add", "--title", "sql"],
    );
    assert_eq!(fs::read_dir(data.join("sq/projects")).unwrap().count(), 1);
    assert!(!root.join(".sift/issues.jsonl.sqlite3").exists());
    assert!(!root.join(".sift/issues.jsonl").exists());
    run(&mut project(&sub), &["show", &id, "--backend", "sqlite"]);
    run(
        project(root).env("SQ_BACKEND", "sqlite"),
        &["--backend", "filesystem", "add", "--title", "json"],
    );
    let path = root.join(".sift/issues.jsonl");
    let bytes = fs::read(&path).unwrap();
    run(&mut project(root), &["--backend", "sqlite", "close", &id]);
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
    db.execute_batch("CREATE TRIGGER reject_edge BEFORE INSERT ON sq_dependencies BEGIN SELECT RAISE(ABORT,'reject'); END;").unwrap();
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

#[test]
fn unconfigured_cli_writes_jsonl() {
    let dir = tempdir().unwrap();
    let id = run(&mut sq(dir.path()), &["add", "--title", "default"]);
    let data = fs::read_to_string(dir.path().join(".sift/issues.jsonl")).unwrap();
    let item: sift_queue::queue::Item = serde_json::from_str(&data).unwrap();
    assert_eq!(item.id, id);
    assert!(!dir.path().join(".sift/issues.jsonl.sqlite3").exists());
}

#[path = "backends/shared.rs"]
mod shared;

#[test]
fn http_url_precedence_and_lost_response_do_not_replay_or_fall_back() {
    use std::io::Read;
    use std::net::TcpListener;
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir(dir.join("sq")).unwrap();
    let cmd = || {
        let mut c = sq(dir);
        c.env("XDG_CONFIG_HOME", dir);
        c
    };
    for source in ["config", "env", "flag"] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/prefix/", listener.local_addr().unwrap());
        let config = if source == "config" { &url } else { "invalid" };
        fs::write(
            dir.join("sq/config.toml"),
            format!("backend='http'\n[http]\nurl='{config}'"),
        )
        .unwrap();
        let mut c = cmd();
        if source == "env" {
            c.env("SQ_HTTP_URL", &url);
        }
        if source == "flag" {
            c.env("SQ_HTTP_URL", "invalid").args(["--http-url", &url]);
        }
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut buf = [0; 26];
            conn.read_exact(&mut buf).unwrap();
            assert!(buf.starts_with(b"POST /prefix/v1/sq/add "));
            drop(conn);
            listener
        });
        let out = c.args(["add", "--title", "lost"]).output().unwrap();
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("outcome unknown"),
            "{out:?}"
        );
        let listener = server.join().unwrap();
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert!(!dir.join(".sift").exists());
    }
}
