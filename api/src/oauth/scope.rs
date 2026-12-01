//! The OAuth scope vocabulary: `read` and `write` (space-delimited on the wire, `write`
//! implies `read`), plus `offline_access`, which is accepted and ignored (every grant gets
//! a refresh token anyway).
//!
//! A granted scope maps onto the existing [`ApiKeyScope`] — the MCP endpoint authorizes a
//! tool call exactly as the REST surface authorizes an API key — and is stored in the OAuth
//! spelling (`read` / `read write`) so a token response can echo it verbatim.

use crate::auth::api_key::ApiKeyScope;

/// The scopes a grant can carry, normalised (`write` ⇒ `read`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GrantedScope {
    /// `read`: search the catalog, read the user's own holdings.
    Read,
    /// `read write`: also add to / edit the user's holdings.
    ReadWrite,
}

/// Why a `scope` parameter was refused: it carried a token outside the vocabulary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownScope(pub String);

impl GrantedScope {
    /// The OAuth (space-delimited) spelling: what is stored and echoed in token responses.
    pub fn as_oauth_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::ReadWrite => "read write",
        }
    }

    /// The individual scope tokens, for the consent page.
    pub fn tokens(self) -> Vec<String> {
        match self {
            Self::Read => vec!["read".to_string()],
            Self::ReadWrite => vec!["read".to_string(), "write".to_string()],
        }
    }

    /// The equivalent API-key scope — what the MCP endpoint authorizes against.
    #[cfg_attr(not(test), allow(dead_code))] // read by the MCP-endpoint seam
    pub fn to_api_key_scope(self) -> ApiKeyScope {
        match self {
            Self::Read => ApiKeyScope::Read,
            Self::ReadWrite => ApiKeyScope::ReadWrite,
        }
    }

    /// Parse a stored scope. Anything but an exact `read write` decays to `Read` (a garbled
    /// row never grants write — the same least-privilege fallback as
    /// [`ApiKeyScope::from_str_lenient`]).
    pub fn from_stored(value: &str) -> Self {
        match parse(Some(value)) {
            Ok(Self::ReadWrite) if value.split_ascii_whitespace().any(|t| t == "write") => {
                Self::ReadWrite
            }
            _ => Self::Read,
        }
    }
}

/// Parse a requested `scope` parameter.
///
/// * absent, blank, or naming only `offline_access` → the default, `read write` (the user
///   can still downgrade it to read-only on the consent page);
/// * any `write` → `read write` (write implies read);
/// * otherwise `read`;
/// * any token outside `read` / `write` / `offline_access` → [`UnknownScope`]
///   (`invalid_scope`). Tokens are case-sensitive (RFC 6749 §3.3).
pub fn parse(raw: Option<&str>) -> Result<GrantedScope, UnknownScope> {
    let mut read = false;
    let mut write = false;
    for token in raw.unwrap_or("").split_ascii_whitespace() {
        match token {
            "read" => read = true,
            "write" => write = true,
            "offline_access" => {}
            other => return Err(UnknownScope(other.to_string())),
        }
    }
    Ok(match (read, write) {
        (_, true) | (false, false) => GrantedScope::ReadWrite,
        (true, false) => GrantedScope::Read,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_or_blank_defaults_to_read_write() {
        assert_eq!(parse(None), Ok(GrantedScope::ReadWrite));
        assert_eq!(parse(Some("")), Ok(GrantedScope::ReadWrite));
        assert_eq!(parse(Some("   ")), Ok(GrantedScope::ReadWrite));
        assert_eq!(parse(Some("offline_access")), Ok(GrantedScope::ReadWrite));
    }

    #[test]
    fn write_implies_read_and_read_alone_is_read() {
        assert_eq!(parse(Some("read")), Ok(GrantedScope::Read));
        assert_eq!(parse(Some("write")), Ok(GrantedScope::ReadWrite));
        assert_eq!(parse(Some("read write")), Ok(GrantedScope::ReadWrite));
        assert_eq!(
            parse(Some("read  offline_access\twrite")),
            Ok(GrantedScope::ReadWrite)
        );
        assert_eq!(parse(Some("offline_access read")), Ok(GrantedScope::Read));
    }

    #[test]
    fn unknown_tokens_are_refused_case_sensitively() {
        assert_eq!(parse(Some("admin")), Err(UnknownScope("admin".to_string())));
        assert_eq!(
            parse(Some("read READ")),
            Err(UnknownScope("READ".to_string()))
        );
        assert!(parse(Some("read mcp:tools")).is_err());
    }

    #[test]
    fn spellings_round_trip_and_map_onto_api_key_scopes() {
        for scope in [GrantedScope::Read, GrantedScope::ReadWrite] {
            assert_eq!(GrantedScope::from_stored(scope.as_oauth_str()), scope);
        }
        assert_eq!(GrantedScope::from_stored("garbage"), GrantedScope::Read);
        assert_eq!(GrantedScope::from_stored(""), GrantedScope::Read);
        assert_eq!(GrantedScope::Read.to_api_key_scope(), ApiKeyScope::Read);
        assert_eq!(
            GrantedScope::ReadWrite.to_api_key_scope(),
            ApiKeyScope::ReadWrite
        );
        assert_eq!(GrantedScope::ReadWrite.tokens(), vec!["read", "write"]);
        assert!(GrantedScope::Read < GrantedScope::ReadWrite);
    }
}
