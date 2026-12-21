//! `GET /api/config`: the deployment facts the SPA (and the packaged app) reads at boot.

use super::harness::*;
use crate::config::Config;

async fn config_body(over: impl FnOnce(&mut Config)) -> Value {
    let mut state = test_state().await;
    let mut config = (*state.config).clone();
    over(&mut config);
    state.config = std::sync::Arc::new(config);
    let app = test_app_over(state);
    let (status, _, body) = send(&app, get("/api/config")).await;
    assert_eq!(status, StatusCode::OK);
    body
}

#[tokio::test]
async fn the_public_site_url_is_served_unless_it_is_loopback() {
    let body = config_body(|_| {}).await;
    assert_eq!(body["public_site_url"], "https://sitemap.test");

    // The unset default: present, and null, so the SPA keeps using the page's own origin.
    let body = config_body(|c| c.public_site_url = "http://localhost:5173".to_string()).await;
    assert_eq!(body.get("public_site_url"), Some(&Value::Null));
}

#[tokio::test]
async fn the_minimum_app_version_is_null_until_configured() {
    let body = config_body(|_| {}).await;
    assert_eq!(body.get("min_app_version"), Some(&Value::Null));

    let body = config_body(|c| c.min_app_version = Some("1.2.3".to_string())).await;
    assert_eq!(body["min_app_version"], "1.2.3");
}
