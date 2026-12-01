//! The two discovery documents a hosted MCP client reads before anything else:
//! RFC 8414 authorization-server metadata and RFC 9728 protected-resource metadata. Both
//! are pure functions of the configured public origin.

use serde_json::{Value, json};

use crate::config::Config;

/// `GET /.well-known/oauth-authorization-server` (RFC 8414).
///
/// `authorization_endpoint` is the SPA's consent page (not an API route): the browser lands
/// there with the raw authorization request in its query string, and the page drives the
/// session-authenticated preview/approve calls. `client_id_metadata_document_supported` is
/// deliberately **not** advertised — only dynamic registration is implemented.
pub fn authorization_server(config: &Config) -> Value {
    let issuer = config.oauth_issuer();
    json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/oauth/authorize"),
        "token_endpoint": format!("{issuer}/api/oauth/token"),
        "registration_endpoint": format!("{issuer}/api/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": ["read", "write", "offline_access"],
        "authorization_response_iss_parameter_supported": true,
    })
}

/// `GET /.well-known/oauth-protected-resource[/api/mcp]` (RFC 9728): the MCP endpoint and
/// the one authorization server that issues tokens for it.
pub fn protected_resource(config: &Config) -> Value {
    json!({
        "resource": config.mcp_resource_url(),
        "authorization_servers": [config.oauth_issuer()],
        "scopes_supported": ["read", "write"],
        "bearer_methods_supported": ["header"],
        "resource_name": "TCGLense",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_are_built_from_the_public_origin() {
        let config = Config {
            public_site_url: "https://cards.example".to_string(),
            ..crate::test_support::test_config()
        };
        let auth = authorization_server(&config);
        assert_eq!(auth["issuer"], "https://cards.example");
        assert_eq!(
            auth["token_endpoint"],
            "https://cards.example/api/oauth/token"
        );
        assert!(auth.get("client_id_metadata_document_supported").is_none());

        let resource = protected_resource(&config);
        assert_eq!(resource["resource"], "https://cards.example/api/mcp");
        assert_eq!(
            resource["authorization_servers"],
            json!(["https://cards.example"])
        );
    }
}
