use std::{fs, path::Path};

use prism_native::prism::config::{ensure_config_file, load_config};

#[test]
fn shipped_examples_require_auth_and_load_with_the_same_routes_and_shared_listeners() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = tempfile::tempdir().unwrap();
    for (ext, empty, configured) in [
        ("toml", "auth_token = \"\"", "auth_token = \"fixture\""),
        ("yaml", "auth_token: \"\"", "auth_token: \"fixture\""),
    ] {
        let name = format!("prism.example.{ext}");
        let example = repo.join(&name);
        let err = load_config(&example).unwrap_err();
        assert!(
            err.to_string()
                .contains("endpoints configured without authentication")
        );
        let text = fs::read_to_string(&example)
            .unwrap()
            .replace(empty, configured);
        fs::write(dir.path().join(name), text).unwrap();
    }
    let toml = load_config(&dir.path().join("prism.example.toml")).unwrap();
    let yaml = load_config(&dir.path().join("prism.example.yaml")).unwrap();
    assert_eq!(toml.admin_addr, "127.0.0.1:8080");
    assert_eq!(toml.admin_addr, yaml.admin_addr);
    assert_eq!(toml.listeners, yaml.listeners);
    assert_eq!(toml.routes, yaml.routes);
    assert_eq!(toml.timeouts, yaml.timeouts);
    assert_eq!(toml.logging, yaml.logging);
    assert!(!toml.tunnel.allow_unauthenticated);
    assert_eq!(
        toml.tunnel.allow_unauthenticated,
        yaml.tunnel.allow_unauthenticated
    );
    // The YAML example additionally advertises WebTransport.
    assert_eq!(yaml.tunnel.endpoints[0].transport, "webtransport");
    assert_eq!(toml.tunnel.endpoints, yaml.tunnel.endpoints[1..]);
}

#[test]
fn first_run_creates_distinct_credentials_and_never_overwrites_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut expected = None;
    let mut seen = std::collections::HashSet::new();
    for (index, ext) in ["toml", "yaml", "yml", "TOML"].into_iter().enumerate() {
        let path = dir
            .path()
            .join(index.to_string())
            .join(format!("local.{ext}"));
        assert!(ensure_config_file(&path).unwrap());
        let before = fs::read(&path).unwrap();
        let mut cfg = load_config(&path).unwrap();
        assert_eq!(cfg.tunnel.endpoints.len(), 1);
        assert_eq!(cfg.tunnel.endpoints[0].listen_addr, ":7000");
        assert_eq!(cfg.tunnel.endpoints[0].transport, "tcp");
        assert!(!cfg.tunnel.allow_unauthenticated);
        let token = std::mem::take(&mut cfg.tunnel.auth_token);
        if let Some(first) = &expected {
            assert_eq!(&cfg, first, "different first-run settings for {ext}");
        } else {
            expected = Some(cfg);
        }
        assert!(!token.is_empty() && token != "prism-tunnel-secret");
        assert!(seen.insert(token));
        assert!(!ensure_config_file(&path).unwrap());
        assert!(before == fs::read(&path).unwrap());
    }
    let custom = dir.path().join("custom.toml");
    fs::write(&custom, "# user settings\n").unwrap();
    assert!(!ensure_config_file(&custom).unwrap());
    assert_eq!(fs::read_to_string(&custom).unwrap(), "# user settings\n");
    let unsupported = dir.path().join("invalid.ini");
    assert!(ensure_config_file(&unsupported).is_err());
    assert!(!unsupported.exists());
}
