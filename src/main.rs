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
    /// Run management, isolated content and private health listeners.
    Serve,
    /// Run a local operator task.
    Admin {
        #[command(subcommand)]
        action: pages::operator::Admin,
    },
    #[command(flatten)]
    Agent(Box<pages::cli::Command>),
    /// Print the operation inventory as JSON.
    Contracts,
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
        Command::Admin { action } => pages::operator::run(action).await?,
        Command::Contracts => println!("{}", pages::registry::describe()),
        Command::Agent(command) => std::process::exit(pages::cli::run(*command).await),
        Command::Serve => {
            let config = Config::load(&args.config)?;
            let url = pages::config::protected_value("DATABASE_URL")?;
            let pool = pages::postgres::connect_with_limit(&url, config.pool_size).await?;
            pages::postgres::verify(&pool).await?;
            let multi_user: bool = sqlx::query_scalar("SELECT multi_user FROM site")
                .fetch_one(&pool)
                .await?;
            let microsoft = if multi_user {
                pages::microsoft::Microsoft::from_env()?
            } else {
                pages::microsoft::Microsoft::default()
            };
            let app = pages::App {
                pool,
                config: config.into(),
                microsoft: microsoft.into(),
                blobs: Default::default(),
            };
            pages::server::serve(app).await?;
        }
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
            pages::postgres::options(&pages::config::protected_value("DATABASE_URL")?)?;
            println!("Configuration OK.");
        }
    }
    Ok(())
}
