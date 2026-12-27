//! Each test owns a private PG16+ cluster, TLS CA, login secrets and directories.
//! No external database URL is accepted, even when DATABASE_URL is present.
#![allow(dead_code)]

use pages::postgres;
use sqlx::{Connection, PgConnection, PgPool};
use std::{
    env, fs,
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;
use uuid::Uuid;

pub struct Postgres {
    pub owner: PgPool,
    pub runtime: PgPool,
    pub owner_url: String,
    pub runtime_url: String,
    pub cluster: Cluster,
}

pub struct Cluster {
    directory: TempDir,
    bin: PathBuf,
    port: u16,
}

fn run(command: &mut Command) {
    let output = command
        .output()
        .expect("PostgreSQL tools and openssl must be installed");
    assert!(
        output.status.success(),
        "{} failed: {}",
        command.get_program().to_string_lossy(),
        String::from_utf8_lossy(&output.stderr)
    );
}

impl Cluster {
    fn new() -> Self {
        let bin = if let Some(bin) = env::var_os("PAGES_TEST_PG_BIN") {
            PathBuf::from(bin)
        } else {
            env::split_paths(&env::var_os("PATH").unwrap_or_default())
                .find(|p| p.join("postgres").is_file())
                .expect("Add PostgreSQL 16+ server tools to PATH or set PAGES_TEST_PG_BIN")
        }
        .canonicalize()
        .unwrap();
        let directory = tempfile::Builder::new()
            .prefix("pages-pg-")
            .tempdir()
            .unwrap();
        let root = directory.path();
        fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
        let this = Self {
            directory,
            bin,
            port: 0,
        };
        run(this.pg("initdb").args([
            "-D",
            "data",
            "-U",
            "postgres",
            "--encoding=UTF8",
            "--no-locale",
            "--auth-local=trust",
            "--auth-host=scram-sha-256",
            "--no-sync",
        ]));
        this.certificates();
        this
    }

    fn pg(&self, program: &str) -> Command {
        let mut c = Command::new(self.bin.join(program));
        c.current_dir(self.directory.path())
            .env_clear()
            .env("HOME", self.directory.path())
            .env("PATH", env::var_os("PATH").unwrap())
            .env("LC_ALL", "C")
            .env("TZ", "UTC");
        if let Some(parent) = self.bin.parent() {
            c.env("LD_LIBRARY_PATH", parent.join("lib"));
        }
        c
    }

    fn certificates(&self) {
        let root = self.directory.path();
        run(Command::new("openssl").current_dir(root).args([
            "req",
            "-new",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-x509",
            "-days",
            "2",
            "-subj",
            "/CN=Pages private fixture CA",
            "-keyout",
            "ca.key",
            "-out",
            "ca.pem",
            "-addext",
            "basicConstraints=critical,CA:TRUE",
        ]));
        run(Command::new("openssl").current_dir(root).args([
            "req",
            "-new",
            "-nodes",
            "-newkey",
            "rsa:2048",
            "-subj",
            "/CN=localhost",
            "-keyout",
            "data/server.key",
            "-out",
            "server.csr",
        ]));
        fs::write(
            root.join("ext.cnf"),
            "subjectAltName=IP:127.0.0.1,DNS:localhost\nextendedKeyUsage=serverAuth\n",
        )
        .unwrap();
        run(Command::new("openssl").current_dir(root).args([
            "x509",
            "-req",
            "-in",
            "server.csr",
            "-CA",
            "ca.pem",
            "-CAkey",
            "ca.key",
            "-CAcreateserial",
            "-days",
            "2",
            "-out",
            "data/server.crt",
            "-extfile",
            "ext.cnf",
        ]));
        fs::set_permissions(
            root.join("data/server.key"),
            fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        fs::write(
            root.join("data/pg_hba.conf"),
            "local all postgres trust\nlocal pages pages_runtime scram-sha-256\nhostssl all all 127.0.0.1/32 scram-sha-256\n",
        )
        .unwrap();
    }

    pub fn start(&mut self) {
        for _ in 0..4 {
            if self.port == 0 {
                self.port = TcpListener::bind("127.0.0.1:0")
                    .unwrap()
                    .local_addr()
                    .unwrap()
                    .port();
            }
            let root = self.directory.path();
            let config = format!(
                "listen_addresses = '127.0.0.1'\nport = {}\nunix_socket_directories = '{}'\n\
                 ssl = on\npassword_encryption = 'scram-sha-256'\n\
                 shared_buffers = '12MB'\nmax_connections = 40\njit = off\n\
                 log_min_error_statement = 'PANIC'\nlog_parameter_max_length_on_error = 0\n",
                self.port,
                root.display().to_string().replace('\'', "''")
            );
            fs::write(root.join("data/postgresql.conf"), config).unwrap();
            let output = self
                .pg("pg_ctl")
                .args(["-D", "data", "-l", "server.log", "-w", "-t", "30", "start"])
                .output()
                .unwrap();
            if output.status.success() {
                return;
            }
            let log = self.log();
            if !log.contains("Address already in use") {
                panic!("private server startup failed: {log}");
            }
            self.port = 0;
        }
        panic!("Could not bind a private loopback server");
    }

    pub fn log(&self) -> String {
        fs::read_to_string(self.directory.path().join("server.log")).unwrap_or_default()
    }

    pub fn stop(&self) {
        if self.directory.path().join("data/postmaster.pid").exists() {
            run(self
                .pg("pg_ctl")
                .args(["-D", "data", "-m", "fast", "-w", "-t", "30", "stop"]));
        }
    }

    pub fn root(&self) -> &Path {
        self.directory.path()
    }

    fn url(&self, role: &str, secret: &str) -> String {
        let mut url = url::Url::parse(&format!(
            "postgresql://{role}:{secret}@127.0.0.1:{}/pages?sslmode=verify-full",
            self.port
        ))
        .unwrap();
        url.query_pairs_mut().append_pair(
            "sslrootcert",
            self.directory.path().join("ca.pem").to_str().unwrap(),
        );
        url.to_string()
    }

    pub async fn admin(&self) -> PgConnection {
        let options = sqlx::postgres::PgConnectOptions::new_without_pgpass()
            .socket(self.directory.path())
            .port(self.port)
            .username("postgres")
            .database("postgres")
            .ssl_mode(sqlx::postgres::PgSslMode::Disable);
        PgConnection::connect_with(&options).await.unwrap()
    }
}

impl Drop for Cluster {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Postgres {
    pub async fn new() -> Self {
        let pg = Self::empty().await;
        if let Err(error) = postgres::migrate(&pg.owner).await {
            panic!(
                "Failed migrating private cluster: {error} {}",
                pg.cluster.log()
            );
        }
        if let Err(error) = postgres::verify(&pg.runtime).await {
            panic!(
                "Failed verifying private cluster: {error} {}",
                pg.cluster.log()
            );
        }
        pg
    }

    pub async fn empty() -> Self {
        let mut cluster = Cluster::new();
        cluster.start();
        let mut admin = cluster.admin().await;
        sqlx::raw_sql(include_str!("../../docs/operators/roles.sql"))
            .execute(&mut admin)
            .await
            .unwrap();
        let owner_password = Uuid::new_v4().simple().to_string();
        let runtime_password = Uuid::new_v4().simple().to_string();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "ALTER ROLE pages_owner PASSWORD '{owner_password}';
            ALTER ROLE pages_runtime PASSWORD '{runtime_password}';"
        )))
        .execute(&mut admin)
        .await
        .unwrap();
        sqlx::query("CREATE DATABASE pages OWNER pages_owner")
            .execute(&mut admin)
            .await
            .unwrap();
        admin.close().await.unwrap();
        let owner_url = cluster.url("pages_owner", &owner_password);
        let runtime_url = cluster.url("pages_runtime", &runtime_password);
        let owner = postgres::connect(&owner_url).await.unwrap();
        let runtime = postgres::connect(&runtime_url).await.unwrap();
        Self {
            owner,
            runtime,
            owner_url,
            runtime_url,
            cluster,
        }
    }
}
