//! `APP_AUTH_REDIRECT_URIS`: the packaged app's sign-in callbacks (see
//! [`crate::handlers::cli_auth`]).
//!
//! A one-time sign-in code is handed to whatever answers one of these URIs, so the list is
//! exact strings, checked when the config loads: anything that isn't plainly an app's own
//! callback refuses to boot. Two shapes are accepted (RFC 8252 §7.1 and §7.2):
//!
//! * a private-use scheme in reverse-DNS form, `app.tcglense.mobile:/auth/callback`;
//! * an `https://` link the app has claimed, on a host that isn't this site's.

use url::{Host, Url};

/// Parse the comma-separated setting, or say what is wrong with the first bad entry.
/// `site_url` is the (already validated) `PUBLIC_SITE_URL`.
pub fn parse_app_redirect_uris(raw: &str, site_url: &str) -> Result<Vec<String>, String> {
    let mut uris: Vec<String> = Vec::new();
    for entry in raw.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        check(entry, site_url)
            .map_err(|why| format!("APP_AUTH_REDIRECT_URIS entry {entry:?} {why}"))?;
        if !uris.iter().any(|u| u == entry) {
            uris.push(entry.to_string());
        }
    }
    Ok(uris)
}

fn check(entry: &str, site_url: &str) -> Result<(), &'static str> {
    const SPELLING: &str = "must be an absolute URI in its normal form, with no user, port, query, \
                            fragment, wildcard or escaped character";

    let (scheme, rest) = entry.split_once(':').ok_or(SPELLING)?;
    // Deliberately narrow. It rules out `?` and `#` (the page appends the query itself), `@`, a
    // port's `:`, `*`, and every character two URL parsers might read differently.
    if !rest.starts_with('/')
        || !rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~/".contains(&b))
    {
        return Err(SPELLING);
    }
    let url = Url::parse(entry).map_err(|_| SPELLING)?;
    // Matching is by exact string, on both ends: a spelling a parser would rewrite (an uppercase
    // host, a dot segment) could never match what the app sends.
    if url.as_str() != entry {
        return Err(SPELLING);
    }
    if scheme == "https" {
        return check_claimed_link(&url, site_url);
    }
    if !is_reverse_dns_scheme(scheme) {
        // Every scheme a browser or an OS already gives a meaning (`http`, `javascript`,
        // `data`, `file`, `intent`, `mailto`, …) has no dot, so this refuses them all.
        return Err(
            "must use the app's own reverse-DNS scheme (such as app.tcglense.mobile:/auth/callback) \
             or a claimed https:// link",
        );
    }
    Ok(())
}

/// A lowercase scheme of two or more dot-separated labels, e.g. `app.tcglense.mobile`.
fn is_reverse_dns_scheme(scheme: &str) -> bool {
    let labels: Vec<&str> = scheme.split('.').collect();
    labels.len() >= 2
        && scheme.starts_with(|c: char| c.is_ascii_lowercase())
        && labels.iter().all(|label| {
            !label.is_empty()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// A claimed link must name a public host other than this site's: when the app isn't installed
/// the browser simply loads the link, and on our own origin that would hand the code to the SPA's
/// JavaScript (and the server's access log).
fn check_claimed_link(url: &Url, site_url: &str) -> Result<(), &'static str> {
    let Some(Host::Domain(host)) = url.host() else {
        return Err("must name a domain, not an IP address");
    };
    if !host.contains('.') || host.ends_with('.') || host.ends_with(".localhost") {
        return Err("must name a public domain");
    }
    let bare = |host: &str| host.strip_prefix("www.").unwrap_or(host).to_string();
    let site = Url::parse(site_url).ok();
    if site.as_ref().and_then(Url::host_str).map(bare) == Some(bare(host)) {
        return Err("must not be on PUBLIC_SITE_URL's own host");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &str = "https://tcglense.app";

    #[test]
    fn unset_is_an_empty_list() {
        assert_eq!(parse_app_redirect_uris("", SITE), Ok(vec![]));
        assert_eq!(parse_app_redirect_uris(" , ", SITE), Ok(vec![]));
    }

    #[test]
    fn accepts_reverse_dns_schemes_and_claimed_links() {
        assert_eq!(
            parse_app_redirect_uris(
                " app.tcglense.mobile:/auth/callback,app.tcglense.mobile://auth/callback,\
                 https://link.tcglense.app/auth/callback,,app.tcglense.mobile:/auth/callback ",
                SITE
            ),
            Ok([
                "app.tcglense.mobile:/auth/callback",
                "app.tcglense.mobile://auth/callback",
                "https://link.tcglense.app/auth/callback",
            ]
            .map(str::to_string)
            .to_vec())
        );
    }

    #[test]
    fn refuses_everything_else() {
        for bad in [
            // The CLI's lane, and plain http.
            "http://127.0.0.1:4000/callback",
            "http://127.0.0.1/callback",
            "http://localhost/callback",
            "http://[::1]/callback",
            "https://127.0.0.1/callback",
            "https://localhost/callback",
            "https://app.localhost/callback",
            "http://link.tcglense.app/auth/callback",
            // Schemes that run something, read something or belong to someone else.
            "javascript:alert(1)",
            "javascript:/alert/",
            "javascript://x.y/callback",
            "data:text/html,x",
            "data:/x",
            "file:///etc/passwd",
            "blob:/x",
            "blob:https://tcglense.app/x",
            "vbscript:/x",
            "about:/blank",
            "about:blank",
            "intent://auth/callback",
            "mailto:/x",
            "tel:/123",
            "sms:/123",
            "ftp://files.example/x",
            "ws://link.example/x",
            "wss://link.example/x",
            "capacitor://localhost",
            // A scheme that isn't reverse-DNS.
            "tcglense:/auth/callback",
            "tcglense.:/auth/callback",
            ".tcglense:/auth/callback",
            "app..tcglense:/auth/callback",
            "9app.tcglense:/auth/callback",
            "App.Tcglense.Mobile:/auth/callback",
            // Parts that could change or widen the target.
            "app.tcglense.mobile:/auth/callback#x",
            "app.tcglense.mobile:/auth/callback?x=1",
            "app.tcglense.mobile:/auth/*",
            "*.tcglense.mobile:/auth/callback",
            "app.tcglense.mobile:/auth/%2e%2e/callback",
            "app.tcglense.mobile:/auth/../callback",
            "app.tcglense.mobile:/auth\\callback",
            "app.tcglense.mobile:/auth callback",
            "app.tcglense.mobile://user@auth/callback",
            "app.tcglense.mobile://auth:80/callback",
            "https://user@link.tcglense.app/callback",
            "https://user:pass@link.tcglense.app/callback",
            "https://*.tcglense.app/callback",
            "https://link.tcglense.app:8443/callback",
            "https://Link.tcglense.app/callback",
            "https://link.tcglense.app./callback",
            "https://link.tcglense.app",
            "https:/link.tcglense.app/callback",
            // No path, or not a URI at all.
            "app.tcglense.mobile:",
            "app.tcglense.mobile:callback",
            "app.tcglense.mobile",
            "/auth/callback",
            "//link.tcglense.app/callback",
            // Our own origin: the code would reach web JavaScript.
            "https://tcglense.app/auth/callback",
            "https://www.tcglense.app/auth/callback",
        ] {
            assert!(parse_app_redirect_uris(bad, SITE).is_err(), "{bad:?}");
            // One bad entry refuses the whole list.
            let list = format!("app.tcglense.mobile:/auth/callback,{bad}");
            assert!(parse_app_redirect_uris(&list, SITE).is_err(), "{list:?}");
        }
    }
}
