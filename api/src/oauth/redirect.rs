//! Redirect URIs: what a client may register, how an authorization request's URI is
//! matched against the registration, and how the response redirect is built.
//!
//! * **Registration** accepts only an absolute `https://` URL, or `http://` on a loopback
//!   host (`localhost`, `127.0.0.1`, `[::1]` — RFC 8252 §7.3 native apps), with no
//!   fragment and no userinfo. Everything else — `javascript:`, `data:`, custom schemes,
//!   plain `http://` to a real host — is refused, so a consent approval can never be
//!   turned into script execution or a cleartext code leak.
//! * **Matching** is exact string comparison, except that a loopback URI ignores the port
//!   (RFC 8252 §7.3: Claude Code registers `http://localhost/callback` and then listens on
//!   a random port) — scheme, host, path and query must still match.
//! * **Building** the response redirect goes through the `url` crate, appending to (never
//!   replacing) any query the registered URI carries.

use url::Url;

/// Most redirect URIs one client may register.
pub const MAX_REDIRECT_URIS: usize = 10;
/// Longest single redirect URI accepted, in bytes.
pub const MAX_REDIRECT_URI_LEN: usize = 2000;

/// Why a redirect URI was refused at registration (the `error_description`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidRedirectUri(pub String);

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

/// Whether a parsed URL is an `http(s)` URL on a loopback host.
fn is_loopback(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(is_loopback_host)
}

/// Validate one redirect URI a client wants to register. Returns the parsed URL.
pub fn validate_for_registration(raw: &str) -> Result<Url, InvalidRedirectUri> {
    let refuse = |why: &str| Err(InvalidRedirectUri(why.to_string()));
    if raw.is_empty() {
        return refuse("redirect_uris must not contain an empty string");
    }
    if raw.len() > MAX_REDIRECT_URI_LEN {
        return refuse("a redirect_uri is too long");
    }
    // The `url` parser silently strips tabs/newlines and trims spaces, so a URI carrying
    // any would be stored as one string and *mean* another. Refuse them outright.
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return refuse("a redirect_uri must not contain whitespace or control characters");
    }
    let Ok(url) = Url::parse(raw) else {
        return refuse("a redirect_uri must be an absolute URL");
    };
    if raw.contains('#') || url.fragment().is_some() {
        return refuse("a redirect_uri must not contain a fragment");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return refuse("a redirect_uri must not contain userinfo");
    }
    match url.scheme() {
        "https" if url.host_str().is_some_and(|h| !h.is_empty()) => Ok(url),
        "http" if is_loopback(&url) => Ok(url),
        "http" => refuse(
            "an http:// redirect_uri must use a loopback host (localhost, 127.0.0.1 or [::1])",
        ),
        _ => refuse("a redirect_uri must use https:// (or http:// on a loopback host)"),
    }
}

/// Whether `presented` (an authorization request's `redirect_uri`) matches one of the
/// client's `registered` URIs: an exact string match, or — when both are loopback URLs —
/// a match on scheme, host, path and query with the port ignored.
pub fn matches_registered(registered: &[String], presented: &str) -> bool {
    if registered.iter().any(|r| r == presented) {
        return true;
    }
    let Ok(presented_url) = Url::parse(presented) else {
        return false;
    };
    if !is_loopback(&presented_url)
        || presented_url.fragment().is_some()
        || !presented_url.username().is_empty()
        || presented_url.password().is_some()
    {
        return false;
    }
    registered.iter().any(|r| {
        Url::parse(r).is_ok_and(|reg| {
            is_loopback(&reg)
                && reg.scheme() == presented_url.scheme()
                && reg.host_str() == presented_url.host_str()
                && reg.path() == presented_url.path()
                && reg.query() == presented_url.query()
        })
    })
}

/// `host[:port]` of a redirect URI (the port only when explicit), for the consent page and
/// the grant list. Empty for an unparseable URI (which can never have been registered).
pub fn display_host(uri: &str) -> String {
    let Ok(url) = Url::parse(uri) else {
        return String::new();
    };
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    }
}

/// Whether a redirect URI points at a loopback host (a native app on the user's machine),
/// for the consent page's "this app runs on your computer" hint.
pub fn is_loopback_uri(uri: &str) -> bool {
    Url::parse(uri).is_ok_and(|u| is_loopback(&u))
}

/// Append `params` to `base`'s query (keeping any query it already has) and serialise.
/// `base` has already been validated against the client's registration, so it parses; the
/// `None` arm exists only so a request path can never panic.
pub fn build(base: &str, params: &[(&str, &str)]) -> Option<String> {
    let mut url = Url::parse(base).ok()?;
    {
        let mut query = url.query_pairs_mut();
        for (key, value) in params {
            query.append_pair(key, value);
        }
    }
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_accepts_https_and_loopback_http() {
        for ok in [
            "https://claude.ai/api/mcp/auth_callback",
            "https://example.com/cb?x=1",
            "https://chatgpt.com:8443/connector/oauth/abc",
            "http://localhost/callback",
            "http://localhost:33418/callback",
            "http://127.0.0.1:9999/cb",
            "http://[::1]:8080/cb",
            "https://localhost/cb",
        ] {
            assert!(
                validate_for_registration(ok).is_ok(),
                "{ok} should register"
            );
        }
    }

    #[test]
    fn registration_refuses_dangerous_or_cleartext_uris() {
        for bad in [
            "",
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "myapp://callback",
            "cursor://anysphere.cursor-retrieval/oauth",
            "file:///etc/passwd",
            "http://example.com/cb",
            "http://localhost.evil.com/cb",
            "http://127.0.0.2/cb",
            "https://example.com/cb#frag",
            "https://example.com/cb#",
            "https://user:pw@example.com/cb",
            "https://user@example.com/cb",
            "/relative/callback",
            "https://example.com/c b",
            "https://example.com/\tcb",
            "ftp://example.com/cb",
        ] {
            assert!(
                validate_for_registration(bad).is_err(),
                "{bad:?} must be refused"
            );
        }
        let too_long = format!("https://example.com/{}", "a".repeat(MAX_REDIRECT_URI_LEN));
        assert!(validate_for_registration(&too_long).is_err());
    }

    #[test]
    fn matching_is_exact_for_non_loopback_uris() {
        let reg = vec!["https://claude.ai/api/mcp/auth_callback".to_string()];
        assert!(matches_registered(
            &reg,
            "https://claude.ai/api/mcp/auth_callback"
        ));
        for miss in [
            "https://claude.ai/api/mcp/auth_callback/",
            "https://claude.ai/api/mcp/auth_callback?x=1",
            "https://CLAUDE.ai/api/mcp/auth_callback",
            "https://claude.ai:443/api/mcp/auth_callback",
            "https://claude.ai:8443/api/mcp/auth_callback",
            "https://evil.example/api/mcp/auth_callback",
        ] {
            assert!(!matches_registered(&reg, miss), "{miss} must not match");
        }
    }

    #[test]
    fn loopback_matching_ignores_only_the_port() {
        let reg = vec!["http://localhost/callback".to_string()];
        assert!(matches_registered(&reg, "http://localhost/callback"));
        assert!(matches_registered(&reg, "http://localhost:51234/callback"));
        // Path, query, host and scheme still have to agree.
        for miss in [
            "http://localhost:51234/other",
            "http://localhost:51234/callback?x=1",
            "http://127.0.0.1:51234/callback",
            "https://localhost:51234/callback",
            "http://localhost:51234/callback#f",
            "http://u@localhost:51234/callback",
        ] {
            assert!(!matches_registered(&reg, miss), "{miss} must not match");
        }

        let reg = vec!["http://127.0.0.1:8000/cb?app=1".to_string()];
        assert!(matches_registered(&reg, "http://127.0.0.1:9000/cb?app=1"));
        assert!(!matches_registered(&reg, "http://127.0.0.1:9000/cb"));

        // A non-loopback registration never gets the port leniency.
        let reg = vec!["https://example.com/cb".to_string()];
        assert!(!matches_registered(&reg, "https://example.com:444/cb"));
    }

    #[test]
    fn display_host_and_loopback_flag() {
        assert_eq!(display_host("https://claude.ai/cb"), "claude.ai");
        assert_eq!(
            display_host("http://localhost:3333/callback"),
            "localhost:3333"
        );
        assert_eq!(display_host("http://[::1]:80/cb"), "[::1]");
        assert_eq!(display_host("not a url"), "");
        assert!(is_loopback_uri("http://127.0.0.1:1/cb"));
        assert!(!is_loopback_uri("https://claude.ai/cb"));
    }

    #[test]
    fn build_appends_to_an_existing_query_and_encodes() {
        assert_eq!(
            build(
                "https://example.com/cb?app=1",
                &[("code", "abc"), ("state", "x y&z")]
            )
            .as_deref(),
            Some("https://example.com/cb?app=1&code=abc&state=x+y%26z")
        );
        assert_eq!(
            build(
                "http://localhost:1234/callback",
                &[("error", "access_denied")]
            )
            .as_deref(),
            Some("http://localhost:1234/callback?error=access_denied")
        );
        assert_eq!(build("::not a url", &[("a", "b")]), None);
    }
}
