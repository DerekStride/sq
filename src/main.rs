use clap::FromArgMatches;
use sift_queue::{build_cli, Cli, Commands};

fn main() {
    let matches = build_cli().get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    let queue = sift_queue::queue::Store::resolve(&cli).unwrap_or_else(|e| {
        eprintln!("Error: {e:#}");
        std::process::exit(1)
    });
    let exit_code = match cli.command {
        Commands::Add(ref args) => sift_queue::cli::commands::add::execute(args, queue),
        Commands::Collect(ref args) => sift_queue::cli::commands::collect::execute(args, queue),
        Commands::List(ref args) => sift_queue::cli::commands::list::execute(args, queue),
        Commands::Show(ref args) => sift_queue::cli::commands::show::execute(args, queue),
        Commands::Edit(ref args) => sift_queue::cli::commands::edit::execute(args, queue),
        Commands::Close(ref args) => {
            sift_queue::cli::commands::status::execute(args, queue, "closed")
        }
        Commands::Rm(ref args) => sift_queue::cli::commands::rm::execute(args, queue),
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
