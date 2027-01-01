//! Shared domain types and stable candidate validation.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeCandidate {
    pub id: String,
    pub repository: String,
    pub pull_request: u64,
    pub base_sha: String,
    pub head_sha: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub changed_paths: Vec<String>,
    #[serde(default)]
    pub required_backends: Vec<String>,
}
impl ChangeCandidate {
    pub fn validate(&self) -> Result<(), CandidateError> {
        if self.id.trim().is_empty() {
            return Err(CandidateError::EmptyId);
        }
        if !self.repository.contains('/') || self.repository.starts_with('/') {
            return Err(CandidateError::InvalidRepository(self.repository.clone()));
        }
        if self.pull_request == 0 {
            return Err(CandidateError::InvalidPullRequest);
        }
        validate_sha(&self.base_sha).map_err(|_| CandidateError::InvalidBaseSha)?;
        validate_sha(&self.head_sha).map_err(|_| CandidateError::InvalidHeadSha)?;
        if self.base_sha == self.head_sha {
            return Err(CandidateError::UnchangedHead);
        }
        let mut seen = BTreeSet::new();
        if self.depends_on.iter().any(|item| !seen.insert(item)) {
            return Err(CandidateError::DuplicateDependency);
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidSha;
pub fn validate_sha(value: &str) -> Result<(), InvalidSha> {
    if (value.len() == 40 || value.len() == 64)
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && value.bytes().any(|b| b != b'0')
    {
        Ok(())
    } else {
        Err(InvalidSha)
    }
}
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CandidateError {
    #[error("candidate id must not be empty")]
    EmptyId,
    #[error("repository must be owner/name: {0}")]
    InvalidRepository(String),
    #[error("pull request number must be positive")]
    InvalidPullRequest,
    #[error("invalid full base SHA")]
    InvalidBaseSha,
    #[error("invalid full head SHA")]
    InvalidHeadSha,
    #[error("base and head SHAs are identical")]
    UnchangedHead,
    #[error("duplicate dependency")]
    DuplicateDependency,
}
/// Exact Git path inventory, not filesystem-normalized names. An empty
/// inventory is not enough evidence for staging a nonempty candidate.
/// Prefix pairs within ONE candidate are legal (file/directory replacement).
pub fn valid_path_inventory(paths: &[String]) -> bool {
    let mut seen = BTreeSet::new();
    !paths.is_empty()
        && paths.iter().all(|path| {
            !path.contains('\0')
                && path
                    .split('/')
                    .all(|part| !part.is_empty() && part != "." && part != "..")
                && seen.insert(path)
        })
}

/// Conservative cross-candidate overlap: identical path or component ancestor.
/// Caller validates both inventories, including original rename/copy paths.
/// O(incoming path components * log(prior paths)), no raw string-prefix aliasing.
pub fn changed_paths_overlap(prior: &BTreeSet<String>, incoming: &[String]) -> bool {
    incoming.iter().any(|path| {
        if prior.contains(path) {
            return true;
        }
        if path
            .match_indices('/')
            .any(|(i, _)| prior.contains(&path[..i]))
        {
            return true;
        }
        let prefix = format!("{path}/");
        prior
            .range(prefix.clone()..)
            .next()
            .is_some_and(|p| p.starts_with(&prefix))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> ChangeCandidate {
        ChangeCandidate {
            id: "pr-1".into(),
            repository: "atto-lang/atto-source.rs".into(),
            pull_request: 1,
            base_sha: "a".repeat(40),
            head_sha: "b".repeat(40),
            depends_on: vec![],
            changed_paths: vec!["src/lib.rs".into()],
            required_backends: vec![],
        }
    }
    #[test]
    fn component_overlap_and_inventory_controls() {
        let set = |p: &str| BTreeSet::from([p.to_owned()]);
        for (a, b, want) in [
            ("src", "src/lib.rs", true),
            ("src/lib.rs", "src", true),
            ("a", "a", true),
            ("a/b", "a/b/c", true),
            ("a", "ab/c", false),
            ("a/b", "a/bb", false),
            ("src/a.rs", "src/b.rs", false),
            ("é", "e\u{301}/x", false),
        ] {
            assert_eq!(changed_paths_overlap(&set(a), &[b.into()]), want);
            assert_eq!(changed_paths_overlap(&set(b), &[a.into()]), want);
        }
        assert!(!valid_path_inventory(&[]));
        for p in ["", "/a", "a/", "a//b", "a/./b", "a/../b", "a\0b"] {
            assert!(!valid_path_inventory(&[p.into()]));
        }
        assert!(!valid_path_inventory(&["a".into(), "a".into()]));
        assert!(valid_path_inventory(&["a".into(), "a/b".into()]));
    }
    #[test]
    fn valid_candidate() {
        assert!(sample().validate().is_ok());
    }
    #[test]
    fn rejects_abbreviated_sha() {
        let mut c = sample();
        c.head_sha = "abc".into();
        assert_eq!(c.validate(), Err(CandidateError::InvalidHeadSha));
    }
    #[test]
    fn rejects_noncanonical_and_zero_sha() {
        for value in ["0".repeat(40), "A".repeat(40), "0".repeat(64)] {
            assert!(validate_sha(&value).is_err());
        }
    }
    #[test]
    fn rejects_duplicate_dependencies() {
        let mut c = sample();
        c.depends_on = vec!["x".into(), "x".into()];
        assert_eq!(c.validate(), Err(CandidateError::DuplicateDependency));
    }
}
