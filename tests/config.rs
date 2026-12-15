use std::process::Command;
use tempfile::tempdir;

fn pages() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pages"));
    cmd.env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap());
    cmd
}

#[test]
fn clean_installation_checks() {
    let dir = tempdir().unwrap();
    let config = dir.path().join("test.toml");
    let valid = include_str!("../docs/operators/local.toml");
    std::fs::write(&config, valid).unwrap();
    let check = || {
        let mut cmd = pages();
        cmd.args(["config", "check", "--config"]).arg(&config);
        cmd
    };
    assert!(pages().arg("--help").output().unwrap().status.success());
    let cursor = pages::secret();
    let run = || {
        let mut cmd = check();
        cmd.env("PAGES_CURSOR_KEY", &cursor).env(
            "DATABASE_URL",
            "postgresql://pages_runtime@localhost/pages?sslmode=verify-full",
        );
        cmd
    };
    for mut bad in [
        check(),
        {
            let mut c = run();
            c.env("PAGES_CURSOR_KEY", "");
            c
        },
        {
            let mut c = run();
            c.env("PAGES_CURSOR_KEY_FILE", &config);
            c
        },
    ] {
        assert!(!bad.output().unwrap().status.success())
    }
    assert!(run().output().unwrap().status.success());
    for key in ["unknown", "trusted_user_header", "trusted_proxy"] {
        std::fs::write(&config, format!("{valid}\n{key}=\"true\"")).unwrap();
        assert!(!run().output().unwrap().status.success());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(pages::config::read_private(&config).is_err());
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(pages::config::read_private(&config).is_ok());
    }
}

#[test]
fn production_proxy_keys_limits_and_environment_boundary() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("pages.toml");
    let base = include_str!("../docs/operators/local.toml")
        .replace("http://localhost:3000", "https://pages.example.test")
        .replace("http://127.0.0.1:3001", "https://content.example.test");
    let broker = "\nbroker_origin='https://private.example.test'\nbroker_bind='127.0.0.1:3005'\n";
    let cursor = pages::secret();
    let proxy = pages::secret();
    let database = "postgresql://pages_runtime@localhost/pages_test?sslmode=verify-full";
    let check = || {
        let mut cmd = pages();
        cmd.args(["config", "check", "--config"])
            .arg(&path)
            .env("PAGES_CURSOR_KEY", &cursor)
            .env("DATABASE_URL", database);
        cmd
    };
    let tls = || {
        let mut cmd = check();
        cmd.env("PAGES_PROXY_KEY", &proxy);
        cmd
    };
    std::fs::write(&path, &base).unwrap();
    assert!(!check().output().unwrap().status.success());
    assert!(tls().output().unwrap().status.success());
    assert!(
        !tls()
            .env(
                "DATABASE_URL",
                "postgresql://wrong@localhost/pages?sslmode=disable"
            )
            .output()
            .unwrap()
            .status
            .success()
    );
    for invalid in [
        "max_file_bytes=0",
        "max_package_bytes=26214401",
        "max_package_bytes=1024",
        "max_file_bytes=10485761",
        "proxy_key='public'",
    ] {
        std::fs::write(&path, format!("{base}\n{invalid}")).unwrap();
        assert!(!tls().output().unwrap().status.success());
    }
    std::fs::write(&path, format!("{base}{broker}")).unwrap();
    assert!(!tls().output().unwrap().status.success());
    assert!(
        !tls()
            .env("PAGES_BROKER_PROXY_KEY", &proxy)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        tls()
            .env("PAGES_BROKER_PROXY_KEY", pages::secret())
            .output()
            .unwrap()
            .status
            .success()
    );
}
