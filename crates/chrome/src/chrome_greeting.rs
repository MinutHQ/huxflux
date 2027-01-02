//! How the extension and the runner prove to each other that they know the same secret, without saying it. Pure.

use std::fmt::Write;

use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign, verify};
use huxflux_kernel::{Result, random};
use serde::Deserialize;

/// Letters and digits that nobody confuses.
const LETTERS: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
/// 80 bits, because whoever sees a proof can try codes as fast as they like.
const CODE_LENGTH: usize = 16;
const TRIES: u8 = 5;
const LIFETIME_MS: i64 = 10 * 60 * 1000;

/// What the extension answers to the runner's number.
#[derive(Debug, Deserialize)]
pub(crate) struct Hello {
    pub(crate) nonce: String,
    pub(crate) proof: String,
    /// It uses the code that the user typed, and not the key from an earlier time.
    pub(crate) pairs: bool,
}

/// For connecting the first time. It works once, for a short while.
#[derive(Debug)]
pub(crate) struct Code {
    pub(crate) text: String,
    pub(crate) expires_at_ms: i64,
    tries: u8,
}

impl Code {
    pub(crate) fn generate(now_ms: i64) -> Result<Self> {
        let letter = |byte: u8| LETTERS.get(usize::from(byte % 32)).copied().map(char::from);
        let text = random::<CODE_LENGTH>()?.into_iter().filter_map(letter).collect();
        Ok(Self { text, expires_at_ms: now_ms + LIFETIME_MS, tries: TRIES })
    }

    /// In groups, as people read it. The extension leaves the lines out.
    pub(crate) fn shown(&self) -> String {
        let letters: Vec<char> = self.text.chars().collect();
        letters.chunks(4).map(String::from_iter).collect::<Vec<_>>().join("-")
    }

    /// Counts each use, also a wrong one.
    pub(crate) fn take(&mut self, now_ms: i64) -> Option<&str> {
        self.tries = self.tries.checked_sub(1)?;
        (now_ms < self.expires_at_ms).then_some(self.text.as_str())
    }
}

/// Each side names itself, so that nobody can send a proof back to where it came from.
pub(crate) fn is_extension(secret: &str, ours: &str, hello: &Hello) -> bool {
    let words = ["extension", ours, &hello.nonce].join("\n");
    let key = Key::new(HMAC_SHA256, secret.as_bytes());
    bytes(&hello.proof).is_some_and(|proof| verify(&key, words.as_bytes(), &proof).is_ok())
}

pub(crate) fn our_proof(secret: &str, ours: &str, hello: &Hello) -> String {
    let words = ["runner", &hello.nonce, ours].join("\n");
    hex(sign(&Key::new(HMAC_SHA256, secret.as_bytes()), words.as_bytes()).as_ref())
}

pub(crate) fn number() -> Result<String> {
    Ok(hex(&random::<32>()?))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02x}").ok();
        text
    })
}

fn bytes(hex: &str) -> Option<Vec<u8>> {
    if !hex.is_ascii() || !hex.len().is_multiple_of(2) {
        return None;
    }
    (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by_extension(secret: &str, ours: &str, theirs: &str) -> Hello {
        let words = ["extension", ours, theirs].join("\n");
        let proof = hex(sign(&Key::new(HMAC_SHA256, secret.as_bytes()), words.as_bytes()).as_ref());
        Hello { nonce: theirs.into(), proof, pairs: false }
    }

    #[test]
    fn only_who_knows_the_secret_can_answer_this_number() {
        let hello = by_extension("secret", "1", "2");
        assert!(is_extension("secret", "1", &hello));
        assert!(!is_extension("other", "1", &hello));
        assert!(!is_extension("secret", "3", &hello), "an answer from before");
        for proof in ["", "0", "zz", "ä", "00"] {
            let hello = Hello { proof: proof.into(), ..by_extension("secret", "1", "2") };
            assert!(!is_extension("secret", "1", &hello), "{proof}");
        }
    }

    #[test]
    fn our_own_proof_is_worth_nothing_as_theirs() {
        let proof = our_proof("secret", "1", &by_extension("secret", "1", "1"));
        assert!(!is_extension("secret", "1", &Hello { nonce: "1".into(), proof, pairs: false }));
    }

    #[test]
    fn a_code_ends_after_its_time_or_after_some_tries() {
        let mut code = Code::generate(0).unwrap();
        assert_eq!((code.text.len(), code.shown().len()), (16, 19));
        assert_ne!(code.text, Code::generate(0).unwrap().text);
        assert!(code.take(LIFETIME_MS).is_none());
        for _ in 1..TRIES {
            assert!(code.take(0).is_some());
        }
        assert!(code.take(0).is_none());
    }
}
