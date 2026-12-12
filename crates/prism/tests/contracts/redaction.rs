use super::admin::{admin, serve};
use prism_native::prism::{admin::ClientProfile, storage::StorageEngine};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use std::sync::Arc;

#[tokio::test]
async fn panel_redacts_both_profile_views_without_changing_stored_tokens() {
    let temp = tempfile::tempdir().unwrap();
    let store = Arc::new(StorageEngine::open(&temp.path().join("panel.redb")).unwrap());
    let mut state = admin();
    state.storage = Some(store.clone());
    let (base, _shutdown) = serve(state).await;
    let http = Client::builder().no_proxy().build().unwrap();
    for (secret, masked) in [
        ("", ""),
        ("abcd", "****"),
        ("abcdefgh", "***efgh"),
        ("令牌abcd", "***abcd"),
        ("令牌xyz", "****"),
    ] {
        let profile: ClientProfile = serde_json::from_value(json!({
            "id":"one","name":"Test","server_addr":"localhost:7000","auth_token":secret
        }))
        .unwrap();
        store.upsert_profile(&profile).unwrap();
        store.save_active_profile_id("one").unwrap();
        for endpoint in ["profiles", "config"] {
            let response = http
                .get(format!("{base}/client/{endpoint}"))
                .bearer_auth("test-panel")
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let json = response.json::<Value>().await.unwrap();
            if endpoint == "profiles" {
                assert_eq!(json[0]["auth_token"], masked);
            } else {
                assert_eq!(json["active_config"]["auth_token"], masked);
                assert_eq!(json["profiles"][0]["auth_token"], masked);
            }
        }
        assert_eq!(
            store.load_profile("one").unwrap().unwrap().auth_token,
            secret
        );
    }
}
