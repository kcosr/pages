use clap::{Parser, Subcommand};
use pages::{Config, Result};
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "Publish and manage interactive pages")]
struct Args {
    #[arg(
        long,
        global = true,
        default_value = "pages.toml",
        env = "PAGES_CONFIG"
    )]
    config: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Validate the installation before serving traffic.
    Config {
        #[command(subcommand)]
        action: ConfigCmd,
    },
}
#[derive(Subcommand)]
enum ConfigCmd {
    Check,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .json()
        .with_writer(std::io::stderr)
        .with_env_filter("pages=info")
        .init();
    if let Err(e) = run(Args::parse()).await {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
async fn run(args: Args) -> Result<()> {
    match args.command {
        Command::Config {
            action: ConfigCmd::Check,
        } => {
            Config::load(&args.config)?;
            println!("Configuration OK.");
        }
    }
    Ok(())
}
