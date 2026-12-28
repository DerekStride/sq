use std::{path::Path, process::Command};

pub fn sq(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_sq"));
    c.current_dir(dir)
        .env_remove("SQ_QUEUE_PATH")
        .env_remove("SQ_BACKEND")
        .env_remove("SQ_HTTP_URL")
        .env_remove("SQ_SQLITE_PATH")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("HOME")
        .env_remove("XDG_DATA_HOME");
    c
}

pub fn run(c: &mut Command, args: &[&str]) -> String {
    let out = c.args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().into()
}
