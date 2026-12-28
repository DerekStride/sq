use crate::support::{run, sq};
use serde_json::Value;
use std::process::Stdio;
use tempfile::tempdir;

#[test]
fn dependency_lifecycle_and_competing_claims() {
    let dir = tempdir().unwrap();
    let command = || {
        let mut c = sq(dir.path());
        c.env("XDG_DATA_HOME", dir.path().join("data"))
            .args(["--backend", crate::BACKEND]);
        if crate::BACKEND == "http" {
            c.env("SQ_HTTP_URL", super::remote::url());
        }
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
        serde_json::from_str::<Value>(&run(&mut command(), &["show", &second, "--json"])).unwrap()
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
