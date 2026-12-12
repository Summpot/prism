//! Provider behavior over loopback. No real API key, zone or DNS is used.
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    body::Bytes,
    http::{HeaderMap, Method, StatusCode, Uri},
};
use prism_native::prism::acme::cloudflare::CloudflareClient;
use serde_json::{Value, json};

struct Mock {
    client: CloudflareClient,
    requests: Arc<Mutex<Vec<(String, Value)>>>,
    server: tokio::task::JoinHandle<()>,
}

impl Mock {
    async fn start(zone: Option<&str>, replies: Vec<(u16, Value)>) -> Self {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        let responses = Arc::new(Mutex::new(VecDeque::from(replies)));
        let app = Router::new().fallback(
            move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
                let seen = seen.clone();
                let responses = responses.clone();
                async move {
                    let body = if body.is_empty() {
                        Value::Null
                    } else {
                        serde_json::from_slice(&body).unwrap()
                    };
                    seen.lock().unwrap().push((format!("{method} {uri}"), body));
                    assert_eq!(headers["authorization"], "Bearer test-only");
                    let (status, value) = responses.lock().unwrap().pop_front().unwrap();
                    (StatusCode::from_u16(status).unwrap(), Json(value))
                }
            },
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = CloudflareClient::with_base_urls(
            "test-only".into(),
            zone.map(str::to_owned),
            url.clone(),
            url,
        );
        Self {
            client,
            requests,
            server,
        }
    }

    fn paths(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.0.clone())
            .collect()
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.server.abort();
    }
}

#[tokio::test]
async fn explicit_zone_precedes_validation_and_listing_uses_first_longest_label_suffix() {
    let explicit = Mock::start(Some(" fixed "), vec![]).await;
    assert_eq!(explicit.client.resolve_zone_id("").await.unwrap(), "fixed");
    assert!(explicit.paths().is_empty());

    let api = Mock::start(
        Some(" "),
        vec![(
            200,
            json!({"success":true,"result":[
                {"id":"short","name":"test"},
                {"id":"partial","name":"bad.example.test"},
                {"id":"other-case","name":"Mybad.example.test"},
                {"id":"first","name":" example.test. "},
                {"id":"second","name":"example.test"}
            ]}),
        )],
    )
    .await;
    let id = api
        .client
        .resolve_zone_id(" *.mybad.example.test... ")
        .await
        .unwrap();
    assert_eq!(id, "first");
    assert_eq!(api.paths(), ["GET /zones?status=active&per_page=50"]);
}

#[tokio::test]
async fn scoped_zone_fallback_tries_each_name_but_never_the_last_label_alone() {
    let api = Mock::start(
        None,
        vec![
            (
                403,
                json!({"success":true,"result":[{"name":"test","id":"wrong"}]}),
            ),
            (
                200,
                json!({"success":false,"result":[{"id":"wrong","name":"svc.sub.example.test"}]}),
            ),
            (200, json!({"success":true,"result":[]})),
            (
                200,
                json!({"success":true,"result":[{"name":"alias.test","id":"scoped"}]}),
            ),
            (200, json!({"success":true})),
            (200, json!("invalid")),
        ],
    )
    .await;
    assert_eq!(
        api.client
            .resolve_zone_id(" *.svc.sub.example.test. ")
            .await
            .unwrap(),
        "scoped"
    );
    let err = api
        .client
        .resolve_zone_id(" *.unknown.test. ")
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "failed to find Cloudflare zone ID for domain:  *.unknown.test. "
    );
    assert_eq!(
        api.client
            .resolve_zone_id(" *. ")
            .await
            .unwrap_err()
            .to_string(),
        "cannot resolve zone ID for empty domain"
    );
    assert_eq!(
        api.paths(),
        [
            "GET /zones?status=active&per_page=50",
            "GET /zones?name=svc.sub.example.test&status=active",
            "GET /zones?name=sub.example.test&status=active",
            "GET /zones?name=example.test&status=active",
            "GET /zones?status=active&per_page=50",
            "GET /zones?name=unknown.test&status=active",
        ]
    );
}
