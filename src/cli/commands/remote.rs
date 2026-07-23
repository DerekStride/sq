use crate::remote::{
    resolve_remote_config, write_remote_config, RemoteApi, RemoteConfig, RemoteFileBackend,
    DEFAULT_SERVER,
};
use crate::{RemoteArgs, RemoteCommands};
use anyhow::{Context, Result};

pub fn execute(args: &RemoteArgs) -> Result<i32> {
    match &args.command {
        RemoteCommands::Create(args) => {
            let server = args.server.as_deref().unwrap_or(DEFAULT_SERVER);
            let api = RemoteApi::new(server)?;
            let queue = api.create_queue(&args.name)?;
            println!("{}", queue.id);
            eprintln!("Created remote queue {} ({})", queue.name, queue.role);
            if !args.no_use {
                let path = write_remote_config(&RemoteConfig {
                    server: api.server().to_string(),
                    queue_id: queue.id,
                })?;
                eprintln!("Configured {}", path.display());
            }
            Ok(0)
        }
        RemoteCommands::List(args) => {
            let server = args.server.as_deref().unwrap_or(DEFAULT_SERVER);
            let queues = RemoteApi::new(server)?.list_queues()?;
            if queues.is_empty() {
                eprintln!("No remote queues found");
            } else {
                for queue in &queues {
                    println!("{}\t{}\t{}", queue.id, queue.role, queue.name);
                }
                eprintln!("{} queue(s)", queues.len());
            }
            Ok(0)
        }
        RemoteCommands::Use(args) => {
            let server = args.server.as_deref().unwrap_or(DEFAULT_SERVER);
            let config = RemoteConfig {
                server: server.to_string(),
                queue_id: args.queue_id.clone(),
            };
            let conflict_dir = std::env::current_dir()?.join(".sift").join("conflicts");
            RemoteFileBackend::connect(config.clone(), conflict_dir)?;
            let path = write_remote_config(&config)?;
            println!("{}", args.queue_id);
            eprintln!("Configured {}", path.display());
            Ok(0)
        }
        RemoteCommands::Share(args) => {
            if args.role != "viewer" && args.role != "editor" {
                anyhow::bail!("Invalid role: {}. Valid: viewer, editor", args.role);
            }
            let (config, _) = resolve_remote_config(None, args.server.as_deref())?
                .context("No hosted queue selected. Run `sq remote use <QUEUE_ID>` first.")?;
            RemoteApi::new(&config.server)?.add_member(
                &config.queue_id,
                &args.login,
                &args.role,
            )?;
            println!("{}", args.login);
            eprintln!("Granted {} access to {}", args.role, args.login);
            Ok(0)
        }
    }
}
