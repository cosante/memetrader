//! Program IDs a [`crate::SignRequest`] may reference. Anything not on
//! the list is denied before this process ever touches a secret key —
//! the one gate between "the lander built a transaction" and "this
//! process actually signs it".
//!
//! Callers (the future `lander`/`launch` crates) declare which program
//! ids a transaction they built references; this crate does not parse
//! Solana wire format itself, so it cannot be fooled by a request that
//! simply omits a program id it actually calls — that is a correctness
//! requirement on the caller, not something `signer` can verify from
//! raw bytes alone without a full transaction decoder (`decode`,
//! FP-11, not yet built).

use std::collections::BTreeSet;

/// Env var the owner's launcher may set to a comma-separated list of
/// base58 program ids this signer process is allowed to sign for.
pub const ALLOWED_PROGRAMS_ENV: &str = "SIGNER_ALLOWED_PROGRAMS";

/// An allow-list of program ids. Empty by default — a signer with no
/// configured allowlist permits nothing, not everything, so forgetting
/// to configure one fails closed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllowedProgramSet {
    programs: BTreeSet<String>,
}

impl AllowedProgramSet {
    /// Build an explicit allowlist.
    pub fn new(programs: impl IntoIterator<Item = String>) -> Self {
        Self {
            programs: programs
                .into_iter()
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect(),
        }
    }

    /// Resolve from [`ALLOWED_PROGRAMS_ENV`] (comma-separated base58
    /// ids), or an empty (deny-everything) set if unset.
    pub fn from_env() -> Self {
        let raw = std::env::var(ALLOWED_PROGRAMS_ENV).unwrap_or_default();
        Self::new(raw.split(',').map(str::to_string))
    }

    /// True if every id in `referenced_programs` is on this allowlist.
    pub fn permits(&self, referenced_programs: &[String]) -> bool {
        referenced_programs
            .iter()
            .all(|p| self.programs.contains(p))
    }

    /// The first referenced program *not* on this allowlist, if any —
    /// used to build a specific [`crate::SignerError::UnauthorizedProgram`].
    pub fn first_unauthorized<'a>(&self, referenced_programs: &'a [String]) -> Option<&'a str> {
        referenced_programs
            .iter()
            .find(|p| !self.programs.contains(p.as_str()))
            .map(String::as_str)
    }

    pub fn contains(&self, program: &str) -> bool {
        self.programs.contains(program)
    }

    pub fn len(&self) -> usize {
        self.programs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.programs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_allowlist_permits_nothing() {
        let set = AllowedProgramSet::default();
        assert!(!set.permits(&["Vote111111111111111111111111111111111111111".to_string()]));
    }

    #[test]
    fn empty_allowlist_permits_an_empty_request() {
        // A request that references no programs at all has nothing to
        // check — vacuously permitted even against a deny-everything
        // allowlist.
        let set = AllowedProgramSet::default();
        assert!(set.permits(&[]));
    }

    #[test]
    fn permits_only_listed_programs() {
        let set = AllowedProgramSet::new(["ProgramA".to_string(), "ProgramB".to_string()]);
        assert!(set.permits(&["ProgramA".to_string()]));
        assert!(set.permits(&["ProgramA".to_string(), "ProgramB".to_string()]));
        assert!(!set.permits(&["ProgramC".to_string()]));
    }

    #[test]
    fn first_unauthorized_reports_the_offending_id() {
        let set = AllowedProgramSet::new(["ProgramA".to_string()]);
        let requested = vec!["ProgramA".to_string(), "ProgramEvil".to_string()];
        assert_eq!(set.first_unauthorized(&requested), Some("ProgramEvil"));
    }

    #[test]
    fn whitespace_and_empty_entries_are_ignored_on_construction() {
        let set = AllowedProgramSet::new([" ProgramA ".to_string(), "".to_string()]);
        assert_eq!(set.len(), 1);
        assert!(set.contains("ProgramA"));
    }
}
