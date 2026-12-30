use std::fmt::Write;

use huxflux_kernel::{Error, Result};
use sha2::{Digest, Sha256};

use crate::access_model::Device;

/// 32 characters, without those that are easily confused: 0, O, 1 and I.
const CODE_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(Error::internal)?;
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02x}").ok();
        text
    })
}

/// The start of a token lets secret scanners recognise one that leaked. Save only its hash.
pub fn new_token(device: Device) -> Result<String> {
    let kind = device.as_str();
    Ok(format!("huxflux_{kind}_{}", hex(&random::<32>()?)))
}

pub(crate) fn new_code() -> Result<String> {
    let letters = random::<8>()?;
    // 256 is a multiple of 32, so every character is equally likely.
    let mut letters = letters.iter().filter_map(|byte| CODE_ALPHABET.get(usize::from(byte % 32)));
    let mut half = || letters.by_ref().take(4).map(|letter| char::from(*letter)).collect::<String>();
    Ok(format!("{}-{}", half(), half()))
}

pub fn hash_token(token: &str) -> String {
    hex(&Sha256::digest(token))
}

/// Accepts a code however the user typed it.
pub(crate) fn hash_code(code: &str) -> String {
    let code: String = code.chars().filter(char::is_ascii_alphanumeric).collect();
    hex(&Sha256::digest(code.to_ascii_uppercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_can_be_typed_in_any_style() {
        assert_eq!(hash_code("AB2C-DE3F"), hash_code(" ab2c de3f"));
        assert_ne!(hash_code("AB2C-DE3F"), hash_code("AB2C-DE3G"));
        assert_eq!(new_code().map(|code| code.len()).ok(), Some(9));
    }
}
