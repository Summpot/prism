use std::process::Command;

#[test]
fn help_keeps_flags_and_environment_names() {
    let help = Command::new(env!("CARGO_BIN_EXE_prism"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let text = String::from_utf8(help.stdout).unwrap();
    for expected in [
        "--config",
        "PRISM_CONFIG",
        "--workdir",
        "PRISM_WORKDIR",
        "--middleware-dir",
        "PRISM_MIDDLEWARE_DIR",
    ] {
        assert!(text.contains(expected), "missing {expected}");
    }
}

#[test]
fn explicit_config_overrides_environment_and_reaches_validation() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("explicit.toml"),
        r#"admin_allow_remote = true
admin_addr = "0.0.0.0:0"
"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("env.toml"), "invalid TOML").unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_prism"))
        .current_dir(dir.path())
        .env("PRISM_CONFIG", "env.toml")
        .env("PRISM_WORKDIR", dir.path())
        .env("PRISM_MIDDLEWARE_DIR", dir.path().join("middlewares"))
        .args(["--config", "explicit.toml"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(!run.status.success());
    assert!(
        stderr.contains("no administrative authentication"),
        "{stderr}"
    );
    assert!(!dir.path().join("prism.redb").exists());
}
