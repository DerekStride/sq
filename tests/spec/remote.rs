use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};
use tempfile::TempDir;

struct Server {
    child: Child,
    _workspace: TempDir,
    url: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    fn start() -> Self {
        let workspace = tempfile::tempdir().unwrap();
        let mut child =
            Command::new(std::env::var_os("SQ_SPEC_SERVER").expect("set SQ_SPEC_SERVER"))
                .current_dir(workspace.path())
                .env("SQ_SQLITE_PATH", workspace.path().join("workspace.db"))
                .env("BIND_ADDR", "127.0.0.1:0")
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
        let stderr = child.stderr.take().unwrap();
        let mut server = Self {
            child,
            _workspace: workspace,
            url: String::new(),
        };
        let mut lines = BufReader::new(stderr).lines();
        let line = lines
            .next()
            .expect("server exited before listening")
            .unwrap();
        server.url = line
            .strip_prefix("Listening on ")
            .expect("expected listening URL")
            .into();
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                eprintln!("{line}");
            }
        });
        server
    }
}

pub fn url() -> String {
    thread_local! { static SERVER: Server = Server::start(); }
    SERVER.with(|s| s.url.clone())
}
