use crate::{Error, Result};

const MAX_NAME: usize = 100;

/// The rule for every name that a person gives to something. Returns it without spaces around it.
pub fn check_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(Error::invalid("invalid_name", format!("Use a name of 1 to {MAX_NAME} characters.")));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_trimmed_and_limited() {
        assert_eq!(check_name(" laptop ").ok(), Some("laptop"));
        assert!(check_name("  ").is_err());
        assert!(check_name(&"å".repeat(100)).is_ok());
        assert!(check_name(&"å".repeat(101)).is_err());
    }
}
