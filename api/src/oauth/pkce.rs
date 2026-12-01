//! PKCE (RFC 7636), `S256` only — OAuth 2.1 forbids `plain`, and every MCP client sends
//! S256. The challenge is `BASE64URL-NOPAD(SHA256(verifier))`: 43 characters of the
//! base64url alphabet.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

/// The only accepted `code_challenge_method`.
pub const METHOD_S256: &str = "S256";

/// Length of an S256 challenge: a 32-byte digest in unpadded base64url.
const CHALLENGE_LEN: usize = 43;
/// RFC 7636 §4.1 verifier bounds.
const VERIFIER_MIN_LEN: usize = 43;
const VERIFIER_MAX_LEN: usize = 128;

fn is_base64url_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// Whether `challenge` looks like an S256 challenge (43 base64url characters). Checked at
/// authorization time so a malformed challenge is refused before a code is ever minted.
pub fn is_valid_challenge(challenge: &str) -> bool {
    challenge.len() == CHALLENGE_LEN && challenge.bytes().all(is_base64url_char)
}

/// Whether `verifier` is a well-formed RFC 7636 verifier: 43–128 characters of
/// `[A-Za-z0-9-._~]`.
pub fn is_valid_verifier(verifier: &str) -> bool {
    (VERIFIER_MIN_LEN..=VERIFIER_MAX_LEN).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

/// The S256 challenge for `verifier`.
pub fn challenge_for(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Whether `verifier` is well-formed and hashes to `challenge`. The challenge is public (it
/// rode the front channel), so a plain comparison leaks nothing worth a constant-time one.
pub fn verify(verifier: &str, challenge: &str) -> bool {
    is_valid_verifier(verifier) && challenge_for(verifier) == challenge
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 7636 Appendix B's worked example.
    const RFC_VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    const RFC_CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

    #[test]
    fn matches_the_rfc_7636_example() {
        assert_eq!(challenge_for(RFC_VERIFIER), RFC_CHALLENGE);
        assert!(verify(RFC_VERIFIER, RFC_CHALLENGE));
        assert!(is_valid_challenge(RFC_CHALLENGE));
    }

    #[test]
    fn a_wrong_verifier_fails() {
        let other = "x".repeat(43);
        assert!(!verify(&other, RFC_CHALLENGE));
    }

    #[test]
    fn verifier_shape_is_enforced() {
        assert!(is_valid_verifier(&"a".repeat(43)));
        assert!(is_valid_verifier(&"a-._~Z9".repeat(18))); // 126 chars
        assert!(!is_valid_verifier(&"a".repeat(42)));
        assert!(!is_valid_verifier(&"a".repeat(129)));
        assert!(!is_valid_verifier(&format!("{}+", "a".repeat(43))));
        assert!(!is_valid_verifier(&format!("{} ", "a".repeat(43))));
        // A malformed verifier never verifies, even against its own digest.
        let short = "abc";
        assert!(!verify(short, &challenge_for(short)));
    }

    #[test]
    fn challenge_shape_is_enforced() {
        assert!(!is_valid_challenge(""));
        assert!(!is_valid_challenge(&"a".repeat(42)));
        assert!(!is_valid_challenge(&"a".repeat(44)));
        // Padded / standard-alphabet base64 is not base64url-nopad.
        assert!(!is_valid_challenge(&format!("{}=", "a".repeat(42))));
        assert!(!is_valid_challenge(&format!("{}+", "a".repeat(42))));
        // The CLI flow's hex SHA-256 (64 chars) is not an S256 challenge.
        assert!(!is_valid_challenge(&"ab".repeat(32)));
    }
}
