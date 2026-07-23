use anyhow::Result;
use clap::FromArgMatches;
use sift_queue::queue::Queue;
use sift_queue::{build_cli, Cli, Commands};
use std::path::PathBuf;

fn main() {
    let matches = build_cli().get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    let queue_flag = cli.queue;
    let remote_queue = cli.remote;
    let remote_server = cli.remote_server;

    let queue = || {
        resolve_queue(
            queue_flag.as_ref(),
            remote_queue.as_deref(),
            remote_server.as_deref(),
        )
    };

    let exit_code = match cli.command {
        Commands::Add(ref args) => {
            queue().and_then(|queue| sift_queue::cli::commands::add::execute(args, queue))
        }
        Commands::Collect(ref args) => {
            queue().and_then(|queue| sift_queue::cli::commands::collect::execute(args, queue))
        }
        Commands::List(ref args) => {
            queue().and_then(|queue| sift_queue::cli::commands::list::execute(args, queue))
        }
        Commands::Show(ref args) => {
            queue().and_then(|queue| sift_queue::cli::commands::show::execute(args, queue))
        }
        Commands::Edit(ref args) => {
            queue().and_then(|queue| sift_queue::cli::commands::edit::execute(args, queue))
        }
        Commands::Close(ref args) => queue()
            .and_then(|queue| sift_queue::cli::commands::status::execute(args, queue, "closed")),
        Commands::Rm(ref args) => {
            queue().and_then(|queue| sift_queue::cli::commands::rm::execute(args, queue))
        }
        Commands::Auth(ref args) => sift_queue::cli::commands::auth::execute(args),
        Commands::Remote(ref args) => sift_queue::cli::commands::remote::execute(args),
        Commands::Prime(ref args) => sift_queue::cli::commands::prime::execute(args),
    };

    match exit_code {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("Error: {}", e);
            std::process::exit(1);
        }
    }
}

fn resolve_queue(
    queue_flag: Option<&PathBuf>,
    explicit_remote: Option<&str>,
    explicit_server: Option<&str>,
) -> Result<Queue> {
    if queue_flag.is_some() && explicit_remote.is_some() {
        anyhow::bail!("--queue and --remote are mutually exclusive");
    }
    if let Some(path) = queue_flag {
        return Ok(Queue::new(path.clone()));
    }
    if explicit_remote.is_none() {
        let env_local = std::env::var_os("SQ_QUEUE_PATH").is_some();
        let env_remote = std::env::var_os("SQ_REMOTE_QUEUE").is_some();
        if env_local && env_remote {
            anyhow::bail!("SQ_QUEUE_PATH and SQ_REMOTE_QUEUE are mutually exclusive");
        }
        if env_local {
            return Ok(Queue::new(sift_queue::queue_path::resolve_queue_path(None)));
        }
    }
    if let Some((config, conflict_dir)) =
        sift_queue::remote::resolve_remote_config(explicit_remote, explicit_server)?
    {
        return Queue::remote(config, conflict_dir);
    }
    Ok(Queue::new(sift_queue::queue_path::resolve_queue_path(None)))
}
