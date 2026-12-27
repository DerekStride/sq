use clap::FromArgMatches;
use sift_queue::{build_cli, queue::Store, Cli, Commands};

fn main() {
    let matches = build_cli().get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    match run(&cli) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("Error: {e:#}");
            std::process::exit(1);
        }
    }
}

fn run(cli: &Cli) -> anyhow::Result<i32> {
    let queue = || Store::resolve(cli);
    match &cli.command {
        Commands::Add(args) => sift_queue::cli::commands::add::execute(args, queue()?),
        Commands::Collect(args) => sift_queue::cli::commands::collect::execute(args, queue()?),
        Commands::List(args) => sift_queue::cli::commands::list::execute(args, queue()?),
        Commands::Show(args) => sift_queue::cli::commands::show::execute(args, queue()?),
        Commands::Edit(args) => sift_queue::cli::commands::edit::execute(args, queue()?),
        Commands::Close(args) => {
            sift_queue::cli::commands::status::execute(args, queue()?, "closed")
        }
        Commands::Rm(args) => sift_queue::cli::commands::rm::execute(args, queue()?),
        Commands::Prime(args) => {
            Store::validate_backend(cli)?;
            sift_queue::cli::commands::prime::execute(args)
        }
    }
}
