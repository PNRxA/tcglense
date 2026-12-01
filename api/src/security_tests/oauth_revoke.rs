//! HTTP-level tests for RFC 7009 token revocation (`POST /api/oauth/revoke`): a client ends
//! its own grant with either of its tokens; another client's token, an unknown token and
//! an unknown client all answer the same empty `200` and revoke nothing; a malformed request
//! is the RFC 6749 error shape; every answer is `no-store`.

use super::harness::*;
use super::oauth::{
    PW, REDIRECT, access_of, approve, assert_oauth_error, connected, form, form_post, new_client,
    params, refresh, refresh_of, resolves,
};

async fn revoke(app: &TestApp, pairs: &[(&str, &str)]) -> (StatusCode, HeaderMap, String) {
    send_text(app, form_post("/api/oauth/revoke", &form(pairs))).await
}

fn assert_empty_ok(status: StatusCode, headers: &HeaderMap, body: &str) {
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.is_empty(), "{body:?}");
    assert_eq!(cache_control(headers), Some("no-store"));
    assert_eq!(headers[axum::http::header::PRAGMA], "no-cache");
}

#[tokio::test]
async fn a_refresh_token_revokes_its_grant() {
    let app = test_app_with_mcp().await;
    let (_, client_id, tokens) = connected(&app, "revoke-refresh@example.com").await;

    let (status, headers, body) = revoke(
        &app,
        &[
            ("token", &refresh_of(&tokens)),
            ("token_type_hint", "refresh_token"),
            ("client_id", &client_id),
        ],
    )
    .await;
    assert_empty_ok(status, &headers, &body);
    assert!(!resolves(&app, &access_of(&tokens)).await);
    let (status, body) = refresh(&app, &client_id, &refresh_of(&tokens)).await;
    assert_oauth_error(status, &body, "invalid_grant");

    // Revoking again is the same empty 200.
    let (status, headers, body) = revoke(
        &app,
        &[("token", &refresh_of(&tokens)), ("client_id", &client_id)],
    )
    .await;
    assert_empty_ok(status, &headers, &body);
}

#[tokio::test]
async fn an_access_token_revokes_its_grant_whatever_the_hint() {
    let app = test_app_with_mcp().await;
    let (_, client_id, tokens) = connected(&app, "revoke-access@example.com").await;

    let (status, headers, body) = revoke(
        &app,
        &[
            ("token", &access_of(&tokens)),
            // A wrong (or unknown) hint is only a hint.
            ("token_type_hint", "refresh_token"),
            ("client_id", &client_id),
        ],
    )
    .await;
    assert_empty_ok(status, &headers, &body);
    assert!(!resolves(&app, &access_of(&tokens)).await);
    let (status, body) = refresh(&app, &client_id, &refresh_of(&tokens)).await;
    assert_oauth_error(status, &body, "invalid_grant");
}

#[tokio::test]
async fn a_revoked_api_token_dies_on_rest_routes() {
    let app = test_app_with_oauth_flags(true, false).await;
    let (session, _) = register(&app, "revoke-rest@example.com", PW).await;
    let client_id = new_client(&app, REDIRECT).await;
    let code = approve(&app, &session, {
        let mut request = params(&client_id);
        request["resource"] = json!("https://sitemap.test/api");
        request
    })
    .await;
    let (status, _, body) = send(
        &app,
        form_post(
            "/api/oauth/token",
            &form(&[
                ("grant_type", "authorization_code"),
                ("client_id", &client_id),
                ("code", &code),
                ("redirect_uri", REDIRECT),
                ("code_verifier", super::oauth::VERIFIER),
            ]),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = access_of(&body);
    let (status, _, _) = send(&app, get_with_bearer("/api/collection/mtg", &token)).await;
    assert_eq!(status, StatusCode::OK);

    let (status, headers, text) = revoke(
        &app,
        &[("token", &refresh_of(&body)), ("client_id", &client_id)],
    )
    .await;
    assert_empty_ok(status, &headers, &text);
    let (status, _, _) = send(&app, get_with_bearer("/api/collection/mtg", &token)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (_, _, list) = send(&app, get_with_bearer("/api/auth/oauth-grants", &session)).await;
    assert_eq!(list["data"], json!([]));
}

#[tokio::test]
async fn another_clients_or_an_unknown_token_revokes_nothing() {
    let app = test_app_with_mcp().await;
    let (_, client_id, tokens) = connected(&app, "revoke-foreign@example.com").await;
    let other_client = new_client(&app, REDIRECT).await;

    for pairs in [
        vec![
            ("token", refresh_of(&tokens)),
            ("client_id", other_client.clone()),
        ],
        vec![
            ("token", access_of(&tokens)),
            ("client_id", other_client.clone()),
        ],
        vec![
            ("token", format!("tcgr_{}", "0".repeat(64))),
            ("client_id", client_id.clone()),
        ],
        vec![
            ("token", "not-a-token".to_string()),
            ("client_id", client_id.clone()),
        ],
        vec![
            ("token", refresh_of(&tokens)),
            ("client_id", "no-such-client".to_string()),
        ],
    ] {
        let pairs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let (status, headers, body) = revoke(&app, &pairs).await;
        assert_empty_ok(status, &headers, &body);
    }
    assert!(resolves(&app, &access_of(&tokens)).await);
    let (status, body) = refresh(&app, &client_id, &refresh_of(&tokens)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
}

#[tokio::test]
async fn a_rotated_out_refresh_token_still_revokes_the_grant() {
    let app = test_app_with_mcp().await;
    let (session, client_id, tokens) = connected(&app, "revoke-rotated@example.com").await;
    let (status, rotated) = refresh(&app, &client_id, &refresh_of(&tokens)).await;
    assert_eq!(status, StatusCode::OK);

    let (status, headers, body) = revoke(
        &app,
        &[("token", &refresh_of(&tokens)), ("client_id", &client_id)],
    )
    .await;
    assert_empty_ok(status, &headers, &body);
    assert!(!resolves(&app, &access_of(&rotated)).await);
    let (_, _, list) = send(&app, get_with_bearer("/api/auth/oauth-grants", &session)).await;
    assert_eq!(list["data"], json!([]));
}

#[tokio::test]
async fn malformed_revocation_requests_answer_rfc_6749_errors() {
    let app = test_app_with_mcp().await;
    let client_id = new_client(&app, REDIRECT).await;

    for body in [
        form(&[("client_id", &client_id)]),
        form(&[("token", ""), ("client_id", &client_id)]),
        form(&[("token", "tcgr_x")]),
        "token=a&token=b&client_id=c".to_string(),
    ] {
        let (status, headers, value) = send(&app, form_post("/api/oauth/revoke", &body)).await;
        assert_oauth_error(status, &value, "invalid_request");
        assert_eq!(cache_control(&headers), Some("no-store"), "{body}");
    }
    // A JSON body is the wrong content type.
    let (status, headers, value) = send(
        &app,
        json_post(
            "/api/oauth/revoke",
            json!({ "token": "tcgr_x", "client_id": client_id }),
        ),
    )
    .await;
    assert_oauth_error(status, &value, "invalid_request");
    assert_eq!(cache_control(&headers), Some("no-store"));
}
