use crate::sha256;

/// The ID of a person in one artifact. `secret` belongs to the home and never changes. Without it, nobody can tell
/// that two of these are the same person.
pub fn person_here(secret: &str, artifact: &str, person: &str) -> String {
    let parts = [secret, artifact, person].map(|part| format!("{}:{part}", part.len()));
    let hash = sha256(parts.concat().as_bytes());
    format!("p_{}", hash.chars().take(24).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_can_not_be_followed_from_one_artifact_to_the_next() {
        let here = person_here("secret", "art_1", "kim");
        assert_eq!(here, person_here("secret", "art_1", "kim"));
        for other in [("secret", "art_2", "kim"), ("other", "art_1", "kim"), ("secret", "art_1k", "im")] {
            assert_ne!(here, person_here(other.0, other.1, other.2));
        }
        assert_eq!(here.len(), 26);
    }
}
