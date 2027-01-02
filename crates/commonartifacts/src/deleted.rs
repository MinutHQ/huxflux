/// Who asks for something, or who made or deleted it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Party<'a> {
    pub person: &'a str,
    /// Whether an agent does it for this person.
    pub is_agent: bool,
}

/// Whether someone hears that an artifact is `gone`. For everyone else it is `not_found`, as if it had never been
/// there. `involved` are those who made it or deleted it.
pub fn hears_of_deletion(asks: Party<'_>, involved: &[Party<'_>]) -> bool {
    involved.iter().any(|one| one.person == asks.person && (one.is_agent || !asks.is_agent))
}
