use crate::support::{run, sq};
use rusqlite::Connection;
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use tempfile::tempdir;

fn add(root: &Path) -> Command {
    let mut cmd = sq(root);
    cmd.args([
        "--backend",
        "sqlite",
        "--sqlite-path",
        "shared.db",
        "add",
        "--title",
        "sq",
    ]);
    cmd
}

// Model a peer that already ships a much newer component schema.
fn install_peer(path: &Path) {
    let db = Connection::open(path).unwrap();
    db.busy_timeout(Duration::from_secs(15)).unwrap();
    db.execute_batch(
        "BEGIN IMMEDIATE;
        PRAGMA application_id=0x4147544C;
        CREATE TABLE IF NOT EXISTS agent_tools_schema_versions (
            tool TEXT PRIMARY KEY NOT NULL, version INTEGER NOT NULL CHECK (version >= 1)
        );
        INSERT INTO agent_tools_schema_versions VALUES ('agent-mail',99);
        CREATE TABLE agent_mail_messages(body TEXT);
        INSERT INTO agent_mail_messages VALUES ('untouched');
        COMMIT;",
    )
    .unwrap();
}

#[test]
fn shared_file_bootstraps_in_either_order_and_concurrently() {
    for order in ["sq first", "peer first", "concurrent"] {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let path = root.join("shared.db");
        if order == "peer first" {
            install_peer(&path);
        }
        let child = add(root)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if order == "concurrent" {
            install_peer(&path);
        }
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{order}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        if order == "sq first" {
            install_peer(&path);
        }
        let id = std::str::from_utf8(&out.stdout).unwrap().trim();
        run(
            &mut sq(root),
            &[
                "--backend",
                "sqlite",
                "--sqlite-path",
                "shared.db",
                "close",
                id,
            ],
        );
        let db = Connection::open(&path).unwrap();
        let number = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(number("PRAGMA application_id"), 0x4147544C);
        assert_eq!(number("PRAGMA user_version"), 0);
        assert_eq!(
            db.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "wal"
        );
        assert_eq!(
            number("SELECT version FROM agent_tools_schema_versions WHERE tool='sq'"),
            1
        );
        assert_eq!(
            number("SELECT version FROM agent_tools_schema_versions WHERE tool='agent-mail'"),
            99
        );
        assert_eq!(
            number("SELECT count(*) FROM agent_mail_messages WHERE body='untouched'"),
            1
        );
        assert_eq!(
            number("SELECT count(*) FROM sq_tasks WHERE status='closed'"),
            1
        );
        assert_eq!(number("SELECT count(*) FROM sqlite_schema WHERE name IN ('tasks','dependencies','queue_items')"),0);
        assert!(!root.join("shared.db.sqlite3").exists());
    }
}

#[test]
fn refuses_foreign_experimental_and_future_databases_before_wal() {
    for (schema,message) in [
        ("CREATE TABLE old(x); DROP TABLE old;","new file"),
        ("PRAGMA application_id=42;","new file"),
        ("PRAGMA application_id=0x53515131; PRAGMA user_version=1;","new file"),
        ("CREATE TABLE other(value TEXT);","new file"),
        ("PRAGMA application_id=0x4147544C;
        CREATE TABLE agent_tools_schema_versions(tool TEXT PRIMARY KEY NOT NULL, version INTEGER NOT NULL CHECK(version>=1));
        INSERT INTO agent_tools_schema_versions VALUES('sq',2);","Unsupported SQ schema version 2"),
    ] {
        let dir=tempdir().unwrap();
        let path=dir.path().join("shared.db");
        Connection::open(&path).unwrap().execute_batch(schema).unwrap();
        let before=fs::read(&path).unwrap();
        assert!(!before.is_empty());
        let out=add(dir.path()).output().unwrap();
        let err=String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && err.contains(message),"{schema}: {err}");
        assert_eq!(fs::read(path).unwrap(),before);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(),1);
    }
}

#[test]
fn failed_migration_keeps_peer_and_rolls_back_sq() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("shared.db");
    install_peer(&path);
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE sq_dependencies(existing TEXT)")
        .unwrap();
    let out = add(dir.path()).output().unwrap();
    assert!(!out.status.success());
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name='sq_tasks'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert_eq!(
        db.query_row(
            "SELECT group_concat(tool) FROM agent_tools_schema_versions",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "agent-mail"
    );
}

#[test]
fn config_env_and_flags_resolve_backend_and_filename_independently() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let config = root.join("config/sq");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("config.toml"),
        "backend='sqlite'\n[sqlite]\npath='data/shared.sqlite3'",
    )
    .unwrap();
    let command = || {
        let mut cmd = sq(root);
        cmd.env("XDG_CONFIG_HOME", root.join("config"))
            .env("HOME", root);
        cmd
    };
    let args = ["add", "--title", "example"];
    run(command().env("SQ_BACKEND", "filesystem"), &args);
    assert!(root.join(".sift/issues.jsonl").exists());
    let out = command()
        .env("SQ_BACKEND", "http")
        .args(args)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("HTTP backend not implemented"));
    assert!(!config.join("data").exists());
    run(
        command()
            .env("SQ_BACKEND", "http")
            .env("SQ_SQLITE_PATH", "env.db")
            .args(["--backend", "sqlite", "--sqlite-path", "flag.db"]),
        &args,
    );
    assert!(root.join("flag.db").is_file());
    assert!(!root.join("env.db").exists());
    run(command().env("SQ_SQLITE_PATH", "env.db"), &args);
    assert!(root.join("env.db").is_file());
    assert!(!config.join("data").exists());
    run(&mut command(), &args);
    assert!(config.join("data/shared.sqlite3").is_file());
    assert!(!root.join(".sift/issues.jsonl.sqlite3").exists());
}

#[test]
fn home_fallback_absolute_path_and_malformed_config() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let config = root.join(".config/sq/config.toml");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    let path = root.join("exact");
    fs::write(&config, "backend = [").unwrap();
    let out = sq(root)
        .env("HOME", root)
        .args(["add", "--title", "test"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("config.toml"));
    assert!(!root.join(".sift").exists());
    fs::write(
        &config,
        format!("backend='sqlite'\n[sqlite]\npath='{}'", path.display()),
    )
    .unwrap();
    run(sq(root).env("HOME", root), &["add", "--title", "test"]);
    assert!(path.is_file());
}

#[test]
fn accepts_symlinked_ancestors_but_rejects_final_symlinks() {
    use std::os::unix::fs::symlink;
    let dir = tempdir().unwrap();
    let root = dir.path();
    let real = root.join("real");
    let alias = root.join("alias");
    fs::create_dir(&real).unwrap();
    symlink(&real, &alias).unwrap();
    let cmd = |name: &str| {
        let mut c = sq(root);
        c.args(["--backend", "sqlite", "--sqlite-path", name]);
        c
    };
    fs::write(real.join("database"), []).unwrap();
    let id = run(&mut cmd("alias/database"), &["add", "--title", "first"]);
    run(&mut cmd("real/database"), &["show", &id]);
    let before = fs::read(real.join("database")).unwrap();
    for target in ["database", "missing"] {
        let link = format!("alias/{target}-link");
        symlink(target, root.join(&link)).unwrap();
        for args in [&["list"][..], &["add", "--title", "second"]] {
            let out = cmd(&link).args(args).output().unwrap();
            assert!(!out.status.success());
            assert!(String::from_utf8_lossy(&out.stderr).contains("symlink"));
        }
    }
    assert_eq!(fs::read(real.join("database")).unwrap(), before);
    assert!(!real.join("missing").exists());
}

#[test]
fn blocked_writer_cannot_write_after_schema_upgrade() {
    let dir = tempdir().unwrap();
    assert!(add(dir.path()).output().unwrap().status.success());
    let db = Connection::open(dir.path().join("shared.db")).unwrap();
    db.execute_batch(
        "BEGIN IMMEDIATE; UPDATE agent_tools_schema_versions SET version=2 WHERE tool='sq';",
    )
    .unwrap();
    let mut child = add(dir.path())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(child.try_wait().unwrap().is_none());
    db.execute_batch("COMMIT").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Unsupported SQ schema version 2"));
    assert_eq!(
        db.query_row("SELECT count(*) FROM sq_tasks", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn xdg_isolates_projects_nested_queues_worktrees_and_global() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let data = root.join("data");
    let project = root.join("main");
    let other = root.join("other");
    let linked = root.join("linked");
    let nested = project.join("package");
    let child = nested.join("src");
    fs::create_dir_all(&child).unwrap();
    fs::create_dir(&other).unwrap();
    let git = |cwd: &Path, args: &[&str]| {
        let out = Command::new("git")
            .current_dir(cwd)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&project, &["init", "-q"]);
    git(&other, &["init", "-q"]);
    git(
        &project,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-qm",
            "init",
        ],
    );
    git(
        &project,
        &["worktree", "add", "--detach", "../linked", "HEAD"],
    );
    fs::create_dir(nested.join(".sift")).unwrap();
    fs::write(nested.join(".sift/issues.jsonl"), "").unwrap();
    let command = |cwd: &Path| {
        let mut cmd = sq(cwd);
        cmd.env("XDG_DATA_HOME", &data).env("SQ_BACKEND", "sqlite");
        cmd
    };
    for (cwd, name) in [
        (&project, "main"),
        (&other, "other"),
        (&linked, "linked"),
        (&child, "package"),
    ] {
        run(&mut command(cwd), &["add", "--title", name]);
    }
    run(
        &mut command(&project),
        &["--global", "add", "--title", "global"],
    );
    for (cwd, name) in [
        (&project, "main"),
        (&other, "other"),
        (&linked, "linked"),
        (&nested, "package"),
    ] {
        let list = run(&mut command(cwd), &["list", "--json"]);
        let items: serde_json::Value = serde_json::from_str(&list).unwrap();
        assert_eq!(items.as_array().unwrap().len(), 1);
        assert_eq!(items[0]["title"], name);
    }
    assert_eq!(fs::read_dir(data.join("sq/projects")).unwrap().count(), 4);
    assert!(data.join("sq/issues.jsonl.sqlite3").is_file());
    assert!(!project.join(".sift").exists());
    assert_eq!(fs::read(nested.join(".sift/issues.jsonl")).unwrap(), b"");
    assert_eq!(
        run(
            command(&project).env("XDG_DATA_HOME", root.join("fresh")),
            &["list", "--json"]
        ),
        "[]"
    );
}

#[test]
fn relative_or_empty_xdg_roots_use_absolute_home() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    fs::create_dir_all(home.join(".config/sq")).unwrap();
    fs::write(home.join(".config/sq/config.toml"), "backend='sqlite'").unwrap();
    fs::create_dir_all(root.join("relative/sq")).unwrap();
    fs::write(root.join("relative/sq/config.toml"), "backend='http'").unwrap();
    for value in ["", "relative"] {
        let cmd = || {
            let mut c = sq(root);
            c.env("HOME", &home)
                .env("XDG_CONFIG_HOME", value)
                .env("XDG_DATA_HOME", value);
            c
        };
        run(&mut cmd(), &["add", "--title", "local"]);
        run(&mut cmd(), &["-g", "add", "--title", "global"]);
        assert!(!root.join(".sift").exists());
        assert_eq!(
            fs::read_dir(home.join(".local/share/sq/projects"))
                .unwrap()
                .count(),
            1
        );
        assert!(home.join(".local/share/sq/issues.jsonl.sqlite3").exists());
        assert!(!root.join("relative/sq/projects").exists());
        assert!(!root.join("relative/sq/issues.jsonl.sqlite3").exists());
    }
    let out = sq(root)
        .env("HOME", "relative")
        .args(["--backend", "sqlite", "add", "--title", "fail"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(!root.join("relative/.local").exists());
    run(
        sq(root)
            .env("SQ_BACKEND", "sqlite")
            .env("SQ_SQLITE_PATH", "exact.db"),
        &["-g", "add", "--title", "explicit"],
    );
    assert!(root.join("exact.db").is_file());
}
