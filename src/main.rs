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
    /// Apply migrations as owner or verify as runtime.
    Db {
        #[command(subcommand)]
        action: DbCmd,
    },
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

#[derive(Subcommand)]
enum DbCmd {
    Migrate,
    Verify,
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
        Command::Db { action } => {
            use pages::{config::protected_value, postgres};
            match action {
                DbCmd::Migrate => {
                    let pool =
                        postgres::connect(&protected_value("PAGES_OWNER_DATABASE_URL")?).await?;
                    postgres::migrate(&pool).await?;
                    postgres::verify_owner(&pool).await?;
                }
                DbCmd::Verify => {
                    let pool = postgres::connect(&protected_value("DATABASE_URL")?).await?;
                    postgres::verify(&pool).await?;
                }
            }
            println!("PostgreSQL schema {} verified.", postgres::VERSION);
        }
        Command::Config {
            action: ConfigCmd::Check,
        } => {
            Config::load(&args.config)?;
            println!("Configuration OK.");
        }
    }
    Ok(())
}
