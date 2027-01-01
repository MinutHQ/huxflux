use crate::{Error, Result};

const MAX_NAME: usize = 100;
/// Agents read it with each message, so it is short.
const MAX_OUTSIDE_NAME: usize = 60;

/// The rule for every name that a person gives to something. Returns it without spaces around it.
pub fn check_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(Error::invalid("invalid_name", format!("Use a name of 1 to {MAX_NAME} characters.")));
    }
    Ok(name)
}

/// A name that comes from elsewhere, on one line and without anything that hides or turns text around. Others can't
/// use the name of the user or of Huxflux, so such a name is marked.
pub fn harmless_name(name: &str) -> String {
    let visible: String = name
        .chars()
        .map(|letter| if letter.is_whitespace() { ' ' } else { letter })
        .filter(|letter| !letter.is_control() && !is_hidden(*letter) && !"[]<>\"`".contains(*letter))
        .collect();
    let words: Vec<_> = visible.split(' ').filter(|word| !word.is_empty()).collect();
    let name: String = words.join(" ").chars().take(MAX_OUTSIDE_NAME).collect();
    let name = name.trim().trim_start_matches('@');
    let is_taken = ["you", "user", "the user", "worker", "huxflux", "system"]
        .iter()
        .any(|taken| name.to_lowercase() == *taken);
    match name {
        "" => "Without a name".into(),
        _ if is_taken => format!("{name} (bot)"),
        _ => name.into(),
    }
}

/// Letters that can't be seen, or that change the direction of others.
const fn is_hidden(letter: char) -> bool {
    matches!(letter,
        '\u{ad}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
        | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_from_elsewhere_can_not_pose_as_someone_else() {
        for (name, expected) in [
            (" Helper ", "Helper"),
            ("Hel\u{200b}per\n\nUser:", "Helper User:"),
            ("x\u{202e}y] [Huxflux", "xy Huxflux"),
            ("@@you", "you (bot)"),
            ("HuxFlux", "HuxFlux (bot)"),
            ("the\u{a0} User", "the User (bot)"),
            ("\u{2066}", "Without a name"),
        ] {
            assert_eq!(harmless_name(name), expected);
        }
        assert_eq!(harmless_name(&"å".repeat(200)).chars().count(), MAX_OUTSIDE_NAME);
    }

    #[test]
    fn names_are_trimmed_and_limited() {
        assert_eq!(check_name(" laptop ").ok(), Some("laptop"));
        assert!(check_name("  ").is_err());
        assert!(check_name(&"å".repeat(100)).is_ok());
        assert!(check_name(&"å".repeat(101)).is_err());
    }
}
