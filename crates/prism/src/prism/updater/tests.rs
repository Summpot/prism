use super::*;

#[test]
fn test_parse_minisign_pubkey() {
    assert!(parse_minisign_pubkey(DEFAULT_PUBKEY).is_ok());
    let raw = "RWR0QYuMdr2/Yo5q7AeOLNFzOd/k8EYc6E55OkIQEH8V0JX0bd0Ri5gI";
    assert!(parse_minisign_pubkey(raw).is_ok());
    assert!(parse_minisign_pubkey("invalid-key").is_err());
}

#[test]
fn test_extract_commit_identifier() {
    assert_eq!(
        extract_commit_identifier("0.1.0-dev.b6b85c5", Some("Prism dev build (b6b85c5)")),
        Some("b6b85c5".to_string())
    );
    assert_eq!(
        extract_commit_identifier("0.1.0-dev.1234567", None),
        Some("1234567".to_string())
    );
    assert_eq!(extract_commit_identifier("0.1.0", None), None);
}

#[test]
fn release_channel_compares_semantic_versions() {
    assert!(is_version_newer("0.9.2", "v0.10.0", None, None, false));
    assert!(!is_version_newer("1.0.0", "1.0.0-rc.2", None, None, false));
    assert!(!is_version_newer("1.0.0+1", "1.0.0+2", None, None, false));
    assert!(!is_version_newer("1.0.0", "invalid", None, None, false));
    assert!(is_version_newer("0.1.0", "0.2.0", None, None, false));
    assert!(!is_version_newer("0.2.0", "0.2.0", None, None, false));
    assert!(!is_version_newer("0.2.0", "0.1.9", None, None, false));
}

#[test]
fn test_parse_minisign_signature() {
    let b64_sig = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSMFFZdU1kcjIvWXNldE9sNkEwd2szSUU5K2dDZkxMcGlPY3RwUFViR3o1TWFjS00vdlR2Z2xzMHFHU2tOOUY4WktqSlh0WFNyYmdCenZIVjFhSFQzNUN1QVprU2ZLdUFnPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzkwNTkyOTYyCWZpbGU6UHJpc21fMC4xLjAtZGV2LmU0MTg4NDdfYW1kNjQuQXBwSW1hZ2UudGFyLmd6CkJUV1hLSjZ6RjV3ejFNKzNySHRkOUJxaUU5SmF2YzZZWTVRUkRjZTNBV0lsYTNXQzhINVFoNGNpYTYxdGdKajQyWTNZM2swdjEya0R5ZUZHTncxR0FnPT0K";
    assert!(parse_minisign_signature(b64_sig).is_ok());
    assert!(parse_minisign_signature("").is_err());
    assert!(parse_minisign_signature("   ").is_err());
    assert!(parse_minisign_signature("not-a-sig").is_err());
}

#[test]
fn test_clean_restart_args() {
    let raw = vec![
        "--autostart",
        "--foo",
        "bar",
        "prism://auth?code=example",
        "PRISM://foo",
    ];
    let cleaned = clean_restart_args(raw);
    assert_eq!(cleaned, vec!["--foo", "bar"]);
    assert!(!cleaned.iter().any(|a| a == "--autostart"));
}

fn platform_assets() -> std::collections::BTreeMap<String, String> {
    serde_json::from_str(include_str!(
        "../../../../../tests/contracts/update_platforms.json"
    ))
    .unwrap()
}

#[test]
fn platform_keys_match_the_release_manifest() {
    let assets = platform_assets();
    for (host, platform) in [
        ("windows", "windows"),
        ("linux", "linux"),
        ("macos", "darwin"),
    ] {
        for arch in ["x86_64", "aarch64"] {
            let key = format!("{platform}-{arch}");
            let bundled = platform_keys(host, arch, true);
            assert_eq!(bundled[0], key);
            // The native client recognizes Windows ARM64 even though it isn't built in CI.
            for alias in bundled {
                assert_eq!(assets.contains_key(*alias), key != "windows-aarch64");
                assert_eq!(assets.get(*alias), assets.get(&key));
            }
            if host != "windows" {
                let binary = platform_keys(host, arch, false);
                assert_eq!(binary, [format!("{key}-bin")]);
                assert!(assets[binary[0]].starts_with("prism-gui_"));
            }
        }
    }
    assert!(platform_keys("windows", "x86", false).is_empty());
    assert!(platform_keys("android", "aarch64", true).is_empty());
}

#[test]
fn signed_assets_must_match_the_host_architecture_and_installation_type() {
    let files = platform_assets();
    let url = |name: &str| format!("https://github.com/SummPot/Prism/releases/download/dev/{name}");
    for (key, expected) in &files {
        for name in files.values() {
            let entry = ManifestPlatform {
                url: url(name),
                signature: "fixture".into(),
            };
            let manifest = UpdateManifest {
                version: "1.2.3".into(),
                notes: None,
                pub_date: None,
                platforms: HashMap::from([(key.clone(), entry)]),
            };
            // MSI is a separate manual download. The automatic Windows path is NSIS.
            let accepted = expected == name && !name.ends_with(".msi");
            assert_eq!(
                signed_platform(&manifest, &[key]).is_some(),
                accepted,
                "{key} / {name}"
            );
        }
    }
}

#[test]
fn a_platform_needs_its_own_nonempty_signature() {
    let url = "https://github.com/SummPot/Prism/releases/download/dev/";
    let setup = format!("{url}Prism_1.2.3_x64-setup.exe");
    let image = format!("{url}Prism_1.2.3_amd64.AppImage");
    let manifest: UpdateManifest = serde_json::from_value(serde_json::json!({
        "version": "v1",
        "platforms": {
            "windows-x86_64": { "url": setup, "signature": "  \t" },
            "windows-x86_64-nsis": { "url": setup, "signature": " signed " },
            "linux-x86_64": { "url": setup, "signature": "misfiled" },
            "linux-x86_64-appimage": { "url": image, "signature": "also-signed" }
        }
    }))
    .unwrap();
    assert!(signed_platform(&manifest, &["missing", "windows-x86_64"]).is_none());
    let selected = signed_platform(
        &manifest,
        &[
            "windows-x86_64",
            "windows-x86_64-nsis",
            "linux-x86_64-appimage",
        ],
    )
    .unwrap();
    assert_eq!(selected.url, setup);
    assert_eq!(selected.signature, " signed ");
    let fallback = signed_platform(&manifest, platform_keys("linux", "x86_64", true)).unwrap();
    assert_eq!(fallback.url, image);
    assert_eq!(fallback.signature, "also-signed");
}

#[test]
fn dev_version_prefers_commit_identity_then_time_then_known_changes() {
    let newer = Some("1970-01-01T00:00:11Z");
    let older = Some("1970-01-01T00:00:09Z");
    let local = "0123456";
    let other = Some("1234567");
    assert!(!dev_update_available(
        local,
        10,
        Some("0123456789"),
        newer,
        true
    ));
    assert!(!dev_update_available(
        "0123456789",
        10,
        Some(local),
        newer,
        true
    ));
    assert!(!dev_update_available(local, 10, other, older, true));
    assert!(!dev_update_available(local, 11, other, newer, true));
    assert!(dev_update_available(local, 10, None, newer, false));
    assert!(dev_update_available(
        local,
        10,
        other,
        Some("bad date"),
        false
    ));
    assert!(dev_update_available(local, 0, other, older, false));
    assert!(!dev_update_available("unknown", 10, other, None, false));
    assert!(dev_update_available("", 10, other, None, true));
    assert_eq!(
        extract_commit_identifier("0.1.0-dev.1234567", Some("build (tag) ( ABCDEF0 )")),
        Some("abcdef0".into())
    );
}
