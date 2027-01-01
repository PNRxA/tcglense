//! The slow-request log (`crate::slow_requests`) on the real router: it is wired where the
//! route template is known, and every route it leaves out still exists.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    extract::{MatchedPath, Request as AxumRequest},
    middleware::{Next, from_fn},
};
use tower::ServiceExt;

use super::harness::*;
use crate::{
    config::Config,
    slow_requests::{HELD_OPEN_ROUTES, tests::CapturedLog},
};

/// A body that never arrives, so a request hangs in its handler's JSON extractor: no database
/// is touched, which paused time and sqlite's worker thread would not get on with.
fn stalled_join() -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/api/tools/mtg/play/rooms/SECRET7/join?token=hunter2")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from_stream(futures_util::stream::pending::<
            Result<bytes::Bytes, std::io::Error>,
        >()))
        .unwrap()
}

#[tokio::test]
async fn the_real_router_logs_the_template_of_a_merged_route() {
    let mut state = test_state().await;
    state.config = Arc::new(Config {
        slow_request_ms: 1000,
        ..state.config.as_ref().clone()
    });
    let router = crate::build_router(state);
    let (log, _guard) = CapturedLog::start();
    tokio::time::pause();
    let response = router.oneshot(stalled_join());
    assert!(
        tokio::time::timeout(Duration::from_secs(3), response)
            .await
            .is_err()
    );

    let lines = log.slow_lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("route=\"/api/tools/{game}/play/rooms/{code}/join\""),
        "{}",
        lines[0]
    );
    assert!(lines[0].contains("aborted=true"), "{}", lines[0]);
    for secret in ["SECRET7", "hunter2", "mtg"] {
        assert!(!lines[0].contains(secret), "{secret} leaked: {}", lines[0]);
    }
}

#[tokio::test]
async fn every_held_open_entry_names_a_real_route() {
    let mut state = test_state().await;
    state.config = Arc::new(Config {
        mcp_enabled: true,
        printers_enabled: true,
        life_devices_enabled: true,
        card_displays_enabled: true,
        ..state.config.as_ref().clone()
    });
    // What the real router matched, read where the slow-request layer reads it.
    let matched = Arc::new(Mutex::new(None::<String>));
    let seen = matched.clone();
    let router = crate::build_router(state).layer(from_fn(move |req: AxumRequest, next: Next| {
        *seen.lock().unwrap() = req
            .extensions()
            .get::<MatchedPath>()
            .map(|path| path.as_str().to_string());
        next.run(req)
    }));

    for route in HELD_OPEN_ROUTES {
        let uri = route.replace(['{', '}'], "");
        send(&router, get(&uri)).await;
        assert_eq!(matched.lock().unwrap().as_deref(), Some(*route));
    }
}
