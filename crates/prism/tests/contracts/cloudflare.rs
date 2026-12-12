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

#[tokio::test]
async fn https_upsert_uses_first_matching_priority_and_keeps_the_existing_id() {
    let api = Mock::start(None, vec![
        (200, json!({"success":true,"result":[
            {"id":"empty","type":"HTTPS","name":"svc.test","data":null},
            {"id":"other","type":"HTTPS","name":"svc.test","data":{"priority":2,"target":".","value":"x"}},
            {"id":"first","type":"HTTPS","name":"svc.test","data":{"priority":1,"target":"old.test","value":"old"}},
            {"id":"second","type":"HTTPS","name":"svc.test","data":{"priority":1,"target":".","value":"old"}}
        ]})),
        (200, json!({"success":true})),
        (403, json!({"success":false,"errors":[{"message":"unavailable"}]})),
        (200, json!({"success":true,"result":{"id":"published"}})),
    ]).await;

    let put = api
        .client
        .publish_https_record("z", " svc.test. ", 1, ".", "alpn=h3")
        .await
        .unwrap();
    assert_eq!(put, "first");
    // A failed list is treated as an empty list by this public API.
    let post = api
        .client
        .publish_https_record("z", "svc.test", 1, ".", "alpn=h3")
        .await
        .unwrap();
    assert_eq!(post, "published");
    assert_eq!(
        api.paths(),
        [
            "GET /zones/z/dns_records?type=HTTPS&name=svc.test",
            "PUT /zones/z/dns_records/first",
            "GET /zones/z/dns_records?type=HTTPS&name=svc.test",
            "POST /zones/z/dns_records",
        ]
    );
    let requests = api.requests.lock().unwrap();
    let expected = json!({
        "type":"HTTPS","ttl":300,"name":"svc.test",
        "data":{"priority":1,"target":".","value":"alpn=h3"}
    });
    assert_eq!(requests[1].1, expected);
    assert_eq!(requests[3].1, expected);
}

#[tokio::test]
async fn record_result_errors_keep_context_and_delete_stays_best_effort() {
    let errors = json!({"success":false,"errors":[
        {"message":"first","code":19},{"message":"second"}
    ]});
    let api = Mock::start(
        None,
        vec![
            (500, json!({"success":true,"result":{"id":"txt"}})),
            (404, Value::Null),
            (400, Value::Null),
            (200, errors.clone()),
            (200, json!({"success":true})),
            (200, errors.clone()),
            (200, json!({"success":true})),
            (200, errors),
            (400, json!("not a record")),
        ],
    )
    .await;
    assert_eq!(
        api.client
            .create_txt_record("z", "claim.test.", "proof")
            .await
            .unwrap(),
        "txt"
    );
    assert_eq!(
        api.requests.lock().unwrap()[0].1,
        json!({"type":"TXT","name":"claim.test.","ttl":60,"content":"proof"})
    );
    api.client.delete_txt_record("z", "txt").await.unwrap();
    api.client.delete_txt_record("z", "txt").await.unwrap();
    assert_eq!(
        api.client
            .create_txt_record("z", "claim.test", "proof")
            .await
            .unwrap_err()
            .to_string(),
        "Cloudflare API error creating TXT record: first; second"
    );
    assert_eq!(
        api.client
            .create_txt_record("z", "claim.test", "proof")
            .await
            .unwrap_err()
            .to_string(),
        "missing record id in Cloudflare response"
    );
    assert_eq!(
        api.client
            .list_https_records("z", "svc.test")
            .await
            .unwrap_err()
            .to_string(),
        "Cloudflare API error listing HTTPS records: first; second"
    );
    assert_eq!(
        api.client
            .publish_https_record("z", "svc.test", 2, ".", "x")
            .await
            .unwrap_err()
            .to_string(),
        "Cloudflare API error creating HTTPS record: first; second"
    );
    assert_eq!(
        api.client
            .list_https_records("z", "svc.test")
            .await
            .unwrap_err()
            .to_string(),
        "parse Cloudflare response (status 400 Bad Request): \"not a record\""
    );
    assert_eq!(api.paths()[1], "DELETE /zones/z/dns_records/txt");
}
