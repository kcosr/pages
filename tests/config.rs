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
