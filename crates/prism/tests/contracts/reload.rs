use std::sync::Arc;

use prism_native::prism::{
    admin::AdminState,
    control::{ControlCallContext, ControlHandler, ControlMethod, ControlPayload},
    telemetry::ReloadSignal,
};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::sync::Barrier;

use super::admin::{admin, serve};

async fn rpc_reload(state: &AdminState, ctx: &ControlCallContext) -> u64 {
    let ControlPayload::Reload { seq } = state.dispatch(ControlMethod::Reload, ctx).await.unwrap()
    else {
        panic!("unexpected reload response");
    };
    seq
}

#[tokio::test]
async fn reload_sequence_keeps_no_subscriber_and_wraparound_behavior() {
    let state = admin();
    let ctx = ControlCallContext {
        identity: Some(state.authenticate("test-panel").await.unwrap()),
        features: state.features(),
    };
    assert_eq!(rpc_reload(&state, &ctx).await, 1);
    assert_eq!(state.reload_tx.borrow().seq, 0);
    let mut rx = state.reload_tx.subscribe();
    state
        .reload_tx
        .send(ReloadSignal { seq: u64::MAX })
        .unwrap();
    rx.borrow_and_update();
    assert_eq!(rpc_reload(&state, &ctx).await, 0);
    assert!(rx.has_changed().unwrap());
    assert_eq!(rx.borrow_and_update().seq, 0);
    let (base, _shutdown) = serve(state).await;
    let http = Client::builder().no_proxy().build().unwrap();
    let response = http
        .post(format!("{base}/reload"))
        .bearer_auth("test-panel")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(response, json!({"seq":1}));
    assert_eq!(rx.borrow().seq, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_reload_requests_do_not_reuse_a_sequence_number() {
    let state = admin();
    let rx = state.reload_tx.subscribe();
    let gate = Arc::new(Barrier::new(4));
    let mut tasks = Vec::new();
    for _ in 0..4 {
        let gate = gate.clone();
        let state = state.clone();
        tasks.push(tokio::spawn(async move {
            let ctx = ControlCallContext {
                identity: Some(state.authenticate("test-panel").await.unwrap()),
                features: state.features(),
            };
            gate.wait().await;
            let mut seen = Vec::new();
            for _ in 0..256 {
                seen.push(rpc_reload(&state, &ctx).await);
            }
            seen
        }));
    }
    let mut replies = Vec::new();
    for task in tasks {
        replies.extend(task.await.unwrap());
    }
    replies.sort_unstable();
    replies.dedup();
    assert_eq!(replies.len(), 1024);
    assert_eq!(replies[0], 1);
    assert_eq!(rx.borrow().seq, 1024);
}
