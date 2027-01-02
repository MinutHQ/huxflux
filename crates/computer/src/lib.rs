//! Tells whether two programs run on the same computer, without telling which one it is.

#![expect(clippy::disallowed_methods, reason = "callers use a thread for blocking work")]

use sha2::{Digest, Sha256};

/// The system's own ID for a computer. It stays here, and others only get a `mark`.
#[derive(Clone)]
pub struct Computer(String);

impl Computer {
    /// Missing where programs can't read it, such as on a phone. Blocks for a moment.
    pub fn this() -> Option<Self> {
        let id = id()?.trim().to_lowercase();
        let is_id = id.len() >= 32 && id.chars().all(|letter| letter.is_ascii_hexdigit() || letter == '-');
        is_id.then_some(Self(id))
    }

    /// Another salt makes another mark, and nobody can tell that both are of the same computer.
    pub fn mark(&self, salt: &str) -> String {
        let hash = Sha256::digest(format!("huxflux computer\n{salt}\n{}", self.0));
        format!("{salt}:{hash:x}")
    }

    pub fn made(&self, mark: &str) -> bool {
        mark.rsplit_once(':').is_some_and(|(salt, _)| self.mark(salt) == mark)
    }
}

#[cfg(target_os = "linux")]
fn id() -> Option<String> {
    ["/etc/machine-id", "/var/lib/dbus/machine-id"]
        .into_iter()
        .filter_map(|file| std::fs::read_to_string(file).ok())
        .find(|id| !id.trim().is_empty())
}

#[cfg(target_os = "macos")]
fn id() -> Option<String> {
    let ask = ["-rd1", "-c", "IOPlatformExpertDevice"];
    let answer = std::process::Command::new("/usr/sbin/ioreg").args(ask).output().ok()?;
    let text = String::from_utf8_lossy(&answer.stdout);
    let (_, rest) = text.split_once("\"IOPlatformUUID\" = \"")?;
    Some(rest.split_once('"')?.0.to_owned())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn id() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_computer_made_a_mark() {
        let (one, other) = (Computer("a".repeat(32)), Computer("b".repeat(32)));
        let mark = one.mark("spl_1:2");
        assert!(one.made(&mark) && one.made(&one.mark("")));
        assert!(!other.made(&mark));
        assert!(!mark.contains(&one.0) && one.mark("other") != mark);
        for nonsense in ["", ":", "spl_1", "spl_1:2:", mark.trim_start_matches('s')] {
            assert!(!one.made(nonsense), "{nonsense}");
        }
    }

    /// Anybody can do the same in another language.
    #[test]
    fn a_mark_is_made_as_the_guide_says() {
        let mark = Computer("0123456789abcdef0123456789abcdef".into()).mark("salt");
        assert_eq!(mark, "salt:4fa4e82b3238bca9e228bdc70a543968c732681ee77d38240fc4aa1ac03bd9f7");
    }

    #[test]
    fn a_program_knows_its_computer_every_time() {
        if let (Some(first), Some(second)) = (Computer::this(), Computer::this()) {
            assert!(second.made(&first.mark("x")));
        }
    }
}
