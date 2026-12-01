//! The two protected resources this authorization server issues tokens for, and the one
//! mapping between a `resource` URL (RFC 8707) and an [`OAuthAudience`].
//!
//! * [`OAuthAudience::Mcp`] — the remote MCP endpoint, `{PUBLIC_SITE_URL}/api/mcp`
//!   ([`Config::mcp_resource_url`]); a valid authorization target only when `MCP_ENABLED`.
//! * [`OAuthAudience::Api`] — the REST API, `{PUBLIC_SITE_URL}/api`
//!   ([`Config::api_resource_url`]); a valid target whenever OAuth is on.
//!
//! A grant (and every code and token under it) is bound to exactly one audience — the
//! resource the user approved — and a token is refused at the other one. Grants and codes
//! store the audience's canonical URL; [`OAuthAudience::of_stored`] reads it back by path,
//! so a stored row keeps its audience even if the public origin is later renamed.

use serde::Serialize;
use url::Url;

use crate::config::Config;

use super::authorize::resource_matches;

/// Which protected resource a grant / token is for. On the wire (the consent preview's and
/// the grants list's `resource_kind`) it is `"mcp"` or `"api"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "OAuthResourceKind"))]
#[serde(rename_all = "lowercase")]
pub enum OAuthAudience {
    Mcp,
    Api,
}

/// A requested `resource` that names neither protected resource this server serves (the
/// caller answers `invalid_target`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownResource;

/// The path of the MCP resource under the public origin.
const MCP_PATH: &str = "/api/mcp";
/// The path of the REST API resource under the public origin.
const API_PATH: &str = "/api";

impl OAuthAudience {
    /// The audience an authorization request asks for.
    ///
    /// * `resource` absent (or empty) → [`Self::Mcp`] when `MCP_ENABLED`, else [`Self::Api`]
    ///   (the pre-existing default for hosted MCP clients that omit RFC 8707's parameter);
    /// * present → the MCP resource (only when `MCP_ENABLED`) or the API resource, compared
    ///   with [`resource_matches`] (scheme/host case-insensitive, one trailing slash
    ///   tolerated); anything else is [`UnknownResource`].
    pub fn from_requested(
        config: &Config,
        requested: Option<&str>,
    ) -> Result<Self, UnknownResource> {
        let Some(requested) = requested.filter(|r| !r.is_empty()) else {
            return Ok(if config.mcp_enabled {
                Self::Mcp
            } else {
                Self::Api
            });
        };
        if config.mcp_enabled && resource_matches(requested, &config.mcp_resource_url()) {
            return Ok(Self::Mcp);
        }
        if resource_matches(requested, &config.api_resource_url()) {
            return Ok(Self::Api);
        }
        Err(UnknownResource)
    }

    /// The canonical resource URL for this audience (what a code / grant stores and the
    /// consent preview shows).
    pub fn canonical_url(self, config: &Config) -> String {
        match self {
            Self::Mcp => config.mcp_resource_url(),
            Self::Api => config.api_resource_url(),
        }
    }

    /// Read the audience back off a stored code / grant `resource` (always a canonical URL
    /// this module produced). Classified by path alone, so an origin rename does not orphan
    /// existing grants. `None` for anything else — such a grant authenticates nowhere.
    pub fn of_stored(stored: &str) -> Option<Self> {
        let url = Url::parse(stored).ok()?;
        match url.path() {
            MCP_PATH => Some(Self::Mcp),
            API_PATH => Some(Self::Api),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(mcp_enabled: bool) -> Config {
        Config {
            public_site_url: "https://cards.example".to_string(),
            oauth_explicitly_enabled: true,
            mcp_enabled,
            ..crate::test_support::test_config()
        }
    }

    #[test]
    fn an_absent_resource_defaults_by_flag() {
        assert_eq!(
            OAuthAudience::from_requested(&config(true), None),
            Ok(OAuthAudience::Mcp)
        );
        assert_eq!(
            OAuthAudience::from_requested(&config(true), Some("")),
            Ok(OAuthAudience::Mcp)
        );
        assert_eq!(
            OAuthAudience::from_requested(&config(false), None),
            Ok(OAuthAudience::Api)
        );
    }

    #[test]
    fn a_requested_resource_maps_to_its_audience() {
        let both = config(true);
        for (requested, audience) in [
            ("https://cards.example/api/mcp", OAuthAudience::Mcp),
            ("HTTPS://Cards.Example/api/mcp/", OAuthAudience::Mcp),
            ("https://cards.example/api", OAuthAudience::Api),
            ("https://cards.example/api/", OAuthAudience::Api),
            ("https://CARDS.example:443/api", OAuthAudience::Api),
        ] {
            assert_eq!(
                OAuthAudience::from_requested(&both, Some(requested)),
                Ok(audience),
                "{requested}"
            );
        }
        for bad in [
            "https://cards.example/",
            "https://cards.example",
            "https://cards.example/api/collection",
            "https://cards.example/API",
            "https://evil.example/api",
            "http://cards.example/api",
            "https://cards.example/api?x=1",
            "not a url",
        ] {
            assert_eq!(
                OAuthAudience::from_requested(&both, Some(bad)),
                Err(UnknownResource),
                "{bad}"
            );
        }
        // Without MCP_ENABLED the MCP resource is not a target at all.
        assert_eq!(
            OAuthAudience::from_requested(&config(false), Some("https://cards.example/api/mcp")),
            Err(UnknownResource)
        );
    }

    #[test]
    fn canonical_urls_round_trip_through_storage() {
        let config = config(true);
        for audience in [OAuthAudience::Mcp, OAuthAudience::Api] {
            let url = audience.canonical_url(&config);
            assert_eq!(OAuthAudience::of_stored(&url), Some(audience));
        }
        assert_eq!(
            OAuthAudience::Api.canonical_url(&config),
            "https://cards.example/api"
        );
        // Classified by path, so a renamed origin keeps its grants' audiences.
        assert_eq!(
            OAuthAudience::of_stored("https://old.example/api/mcp"),
            Some(OAuthAudience::Mcp)
        );
        assert_eq!(OAuthAudience::of_stored("https://x.example/other"), None);
        assert_eq!(OAuthAudience::of_stored("garbage"), None);
    }
}
