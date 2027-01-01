use huxflux_kernel::{Result, Token, hash_secret, random};

use crate::access_model::Device;

/// 32 characters, without those that are easily confused: 0, O, 1 and I.
const CODE_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

pub fn new_token(device: Device) -> Result<String> {
    Ok(Token::generate(device.as_str())?.reveal().to_owned())
}

pub(crate) fn new_code() -> Result<String> {
    let letters = random::<8>()?;
    // 256 is a multiple of 32, so every character is equally likely.
    let mut letters = letters.iter().filter_map(|byte| CODE_ALPHABET.get(usize::from(byte % 32)));
    let mut half = || letters.by_ref().take(4).map(|letter| char::from(*letter)).collect::<String>();
    Ok(format!("{}-{}", half(), half()))
}

/// Short, because it only has to differ from the few that wait at the same time.
pub(crate) fn new_short_code() -> Result<String> {
    Ok(new_code()?.chars().take(4).collect())
}

/// Accepts a code however the user typed it.
pub(crate) fn is_same_code(code: &str, typed: &str) -> bool {
    hash_code(code) == hash_code(typed)
}

pub fn hash_token(token: &str) -> String {
    hash_secret(token)
}

/// Accepts a code however the user typed it.
pub(crate) fn hash_code(code: &str) -> String {
    let code: String = code.chars().filter(char::is_ascii_alphanumeric).collect();
    hash_secret(&code.to_ascii_uppercase())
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
