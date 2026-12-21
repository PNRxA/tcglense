//! The pairing code a person reads off a device (a printer, a life counter, a card display) and types into the SPA.
//!
//! Eight characters from a 32-letter alphabet with no look-alikes (no `0`/`O`, `1`/`I`) —
//! 40 bits — shown as `XXXX-XXXX`. Matching is case-insensitive and ignores `-` and
//! whitespace, so `abcd efgh`, `ABCD-EFGH` and `abcdefgh` are one code. Only the SHA-256 of
//! the normalised form is stored.

use rand::RngExt;

/// The code alphabet: A–Z and 2–9 without `O`, `I`, `0` and `1`.
pub const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Characters in a code (without the separator).
pub const CODE_LEN: usize = 8;

/// A fresh code in its normalised (separator-less, upper-case) form.
pub fn generate() -> String {
    let mut rng = rand::rng();
    (0..CODE_LEN)
        .map(|_| ALPHABET[rng.random_range(0..ALPHABET.len())] as char)
        .collect()
}

/// The display form: `ABCD-EFGH`.
pub fn display(normalised: &str) -> String {
    let (head, tail) = normalised.split_at(normalised.len().min(CODE_LEN / 2));
    format!("{head}-{tail}")
}

/// Normalise what a person typed: drop `-` and whitespace, upper-case. `None` unless the
/// result is exactly [`CODE_LEN`] characters of [`ALPHABET`] — a malformed code is answered
/// exactly like an unknown one by the callers.
pub fn normalise(typed: &str) -> Option<String> {
    let code: String = typed
        .chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let valid = code.len() == CODE_LEN && code.bytes().all(|b| ALPHABET.contains(&b));
    valid.then_some(code)
}

/// What the store persists and looks up by.
pub fn hash(normalised: &str) -> String {
    crate::auth::secret::sha256_hex(normalised)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_codes_are_in_the_alphabet_and_round_trip_through_display() {
        for _ in 0..200 {
            let code = generate();
            assert_eq!(code.len(), CODE_LEN);
            let shown = display(&code);
            assert_eq!(shown.len(), CODE_LEN + 1);
            assert_eq!(&shown[4..5], "-");
            assert_eq!(normalise(&shown).as_deref(), Some(code.as_str()));
        }
    }

    #[test]
    fn matching_ignores_case_separators_and_spaces() {
        assert_eq!(normalise("abcd-efgh").as_deref(), Some("ABCDEFGH"));
        assert_eq!(normalise(" ab cd\tef-gh ").as_deref(), Some("ABCDEFGH"));
        assert_eq!(normalise("ABCDEFGH").as_deref(), Some("ABCDEFGH"));
    }

    #[test]
    fn look_alikes_and_wrong_lengths_are_rejected() {
        assert_eq!(normalise("ABCD-EFG0"), None);
        assert_eq!(normalise("ABCD-EFGO"), None);
        assert_eq!(normalise("ABCD-EFG1"), None);
        assert_eq!(normalise("ABCD-EFGI"), None);
        assert_eq!(normalise("ABCD-EFG"), None);
        assert_eq!(normalise("ABCD-EFGHJ"), None);
        assert_eq!(normalise("ÄBCD-EFGH"), None);
    }
}
