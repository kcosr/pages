use crate::{
    Error, Result, audit, auth,
    config::{protected_value, read_private},
    postgres, recovery,
};
use clap::Subcommand;
use serde_json::json;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Subcommand)]
pub enum Admin {
    /// Create the one initial local account on an empty installation.
    Bootstrap {
        #[arg(long, default_value = "owner")]
        login: String,
        #[arg(long, default_value = "Owner")]
        name: String,
        #[arg(long)]
        password_file: Option<PathBuf>,
    },
    /// Allow team administration without widening access to personal pages.
    EnableMultiUser {
        #[arg(long)]
        confirm: bool,
    },
    /// Replace the sole owner's password on a single-user installation.
    ResetOwnerPassword {
        #[arg(long)]
        password_file: Option<PathBuf>,
    },
    /// Reset a current or former local administrator through the operator channel.
    ResetAdminPassword {
        #[arg(long)]
        login: String,
        #[arg(long)]
        password_file: Option<PathBuf>,
    },
    /// Inspect, approve or decline a separately requested transfer of ownership.
    Recovery {
        #[arg(value_parser=["inspect","apply","reject"])]
        action: String,
        id: Uuid,
    },
    /// Bind or disable an independent recovery operator's protected key.
    RecoveryOperator {
        #[arg(value_parser=["enroll","replace","disable"])]
        action: String,
        user_id: Uuid,
    },
    /// Index missing current publications while text indexing is enabled.
    RebuildSearch,
}
async fn verifier(file: Option<PathBuf>) -> Result<String> {
    let password = if let Some(path) = file {
        read_private(&path)?
            .trim_end_matches(['\r', '\n'])
            .to_string()
    } else {
        let p = rpassword::prompt_password("New password: ")?;
        if p != rpassword::prompt_password("Repeat password: ")? {
            return Err(Error::bad("Passwords differ."));
        }
        p
    };
    auth::hash_password(&password).await
}

pub async fn run(action: Admin) -> Result<()> {
    if matches!(action, Admin::RebuildSearch) {
        let pool = postgres::connect(&protected_value("DATABASE_URL")?).await?;
        postgres::verify(&pool).await?;
        crate::library::rebuild(&pool).await?;
        println!("Search projection caught up.");
        return Ok(());
    }
    let pool = postgres::connect(&protected_value("PAGES_OWNER_DATABASE_URL")?).await?;
    postgres::verify_owner(&pool).await?;
    if let Admin::Recovery { action, id } = action {
        println!("{}", recovery::decide(&pool, &action, id).await?);
        return Ok(());
    }
    if let Admin::RecoveryOperator { action, user_id } = action {
        println!(
            "{}",
            recovery::manage_operator(&pool, &action, user_id).await?
        );
        return Ok(());
    }
    let password = match &action {
        Admin::Bootstrap { password_file, .. }
        | Admin::ResetOwnerPassword { password_file }
        | Admin::ResetAdminPassword { password_file, .. } => {
            Some(verifier(password_file.clone()).await?)
        }
        _ => None,
    };
    let mut tx = pool.begin().await?;
    let multi: bool = sqlx::query_scalar("SELECT multi_user FROM site FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM principals")
        .fetch_one(&mut *tx)
        .await?;
    let (event, result) = match action {
        Admin::Bootstrap { login, name, .. } if n == 0 && !multi => {
            let uid = auth::create_user(&mut tx, &login, &name, password.as_deref().unwrap(), true)
                .await?;
            ("bootstrap", json!({"user_id":uid,"login":login}))
        }
        Admin::Bootstrap { .. } => return Err(Error::bad("Installation already initialized.")),
        Admin::EnableMultiUser { confirm } => {
            if !confirm {
                return Err(Error::bad(
                    "Use --confirm to permanently enable team administration.",
                ));
            }
            if n == 0 {
                return Err(Error::bad("Bootstrap the local owner first."));
            }
            if multi {
                println!("Multiple users already enabled.");
                return Ok(());
            }
            sqlx::query("UPDATE site SET multi_user=true, access_version=access_version+1")
                .execute(&mut *tx)
                .await?;
            ("enable_multi_user", json!({"multi_user":true}))
        }
        Admin::ResetOwnerPassword { .. } | Admin::ResetAdminPassword { .. } => {
            let login = match action {
                Admin::ResetAdminPassword { login, .. } if multi => Some(login),
                Admin::ResetOwnerPassword { .. } if !multi && n == 1 => None,
                _ => {
                    return Err(Error::bad(
                        "Select the reset command for the installed mode.",
                    ));
                }
            };
            let (id,login):(Uuid,String)=sqlx::query_as("UPDATE users SET password_hash=$1 WHERE ever_administrator AND local_login IS NOT NULL AND ($2::text IS NULL OR local_login=$2) RETURNING id,local_login")
                .bind(password).bind(login).fetch_one(&mut *tx).await?;
            auth::invalidate(&mut tx, id, "security").await?;
            auth::clear_login_window(&mut tx, &login).await?;
            ("reset_password", json!({"user_id":id}))
        }
        _ => unreachable!(),
    };
    audit(&mut tx, None, None, event, &result).await?;
    tx.commit().await?;
    println!("{result}");
    Ok(())
}
