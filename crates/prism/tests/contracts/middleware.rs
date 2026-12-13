use super::admin::{admin, serve};
use prism_native::prism::{
    control::{ControlCallContext, ControlHandler, ControlMethod},
    middleware::get_dynamic_middleware_config,
    middleware_settings::Target,
    storage::StorageEngine,
};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use std::sync::Arc;

#[test]
fn discovery_templates_keep_both_public_import_paths_and_placeholder_aliases() {
    use prism_native::prism::{middleware, tunnel::fake_lan};

    for render in [fake_lan::render_payload, middleware::render_payload] {
        let template = "{prefix}/{motd_prefix} {name}/{service}/{service_name}:{port} {unknown}";
        assert_eq!(
            render(template, "LAN", "demo", 25565),
            "LAN/LAN demo/demo/demo:25565 {unknown}"
        );
    }
}

#[tokio::test]
async fn custom_overrides_can_be_written_remotely_but_are_not_builtin_schemas() {
    let root = tempfile::tempdir().unwrap();
    let mut state = admin();
    let store = Arc::new(StorageEngine::open(&root.path().join("remote.redb")).unwrap());
    state.storage = Some(store.clone());
    let context = ControlCallContext {
        identity: Some(state.authenticate("test-panel").await.unwrap()),
        features: state.features(),
    };
    let (base, _shutdown) = serve(state.clone()).await;
    let http = Client::builder().no_proxy().build().unwrap();
    let url = format!("{base}/middlewares/CustomTest.wat/config");

    let data = json!({"enabled":true,"nested":{"label":"example"}});
    let reply = http
        .put(&url)
        .bearer_auth("test-panel")
        .json(&data)
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::OK);
    assert_eq!(
        reply.json::<Value>().await.unwrap(),
        json!({"status":"ok","name":"CustomTest","config":data})
    );
    assert_eq!(
        store.load_middleware_config("customtest").unwrap().unwrap()["enabled"],
        true
    );
    assert_eq!(
        get_dynamic_middleware_config("CustomTest").unwrap()["nested"],
        data["nested"]
    );

    let missing = http
        .get(&url)
        .bearer_auth("test-panel")
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    let err = state
        .dispatch(
            ControlMethod::MiddlewareConfig {
                name: "CustomTest.wat".into(),
            },
            &context,
        )
        .await
        .unwrap_err();
    assert_eq!(err.http_status(), 404);
    assert_eq!(missing.json::<Value>().await.unwrap()["error"], err.message);

    let reset = state
        .dispatch(
            ControlMethod::ResetMiddlewareConfig {
                name: "CustomTest.wat".into(),
            },
            &context,
        )
        .await
        .unwrap();
    assert_eq!(
        reset.to_json_value(),
        json!({"status":"ok","name":"CustomTest","reset":true})
    );
    assert!(
        store
            .load_middleware_config("customtest")
            .unwrap()
            .is_none()
    );
    assert!(get_dynamic_middleware_config("CustomTest").is_none());
}

#[test]
fn local_updates_reject_unknown_builtin_names() {
    let root = tempfile::tempdir().unwrap();
    let db = StorageEngine::open(&root.path().join("local.redb")).unwrap();
    let name = "MissingLocal.wat";
    let put =
        (|| -> anyhow::Result<_> { Target::builtin(name)?.save(Some(&db), &Default::default()) })()
            .unwrap_err();
    let reset =
        (|| -> anyhow::Result<_> { Target::builtin(name)?.reset(Some(&db)) })().unwrap_err();
    assert!(db.load_middleware_config("missinglocal").unwrap().is_none());
    for err in [put, reset] {
        assert!(
            err.to_string()
                .contains("middleware 'MissingLocal.wat' not found")
        );
    }
    assert!(get_dynamic_middleware_config("missinglocal").is_none());
}
