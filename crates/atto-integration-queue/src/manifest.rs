use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub schema_version: u32,
    pub batch_id: String,
    #[serde(default)]
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    pub repository: String,
    pub pull_request: u64,
    pub base_branch: String,
    pub base_sha: String,
    pub head_sha: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RepositoryRef {
    pub repository: String,
    pub pull_request: u64,
    pub head_sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    UnsupportedSchema(u32),
    EmptyBatchId,
    InvalidBatchId(String),
    EmptyCandidateId,
    InvalidCandidateId(String),
    InvalidBranch(String),
    DuplicateDependency {
        candidate: String,
        dependency: String,
    },
    DuplicateCandidateId(String),
    InvalidRepository(String),
    InvalidPullRequest(String),
    InvalidSha {
        candidate: String,
        field: &'static str,
    },
    DuplicateRepositoryPr(String),
    UnknownDependency {
        candidate: String,
        dependency: String,
    },
    SelfDependency(String),
    DependencyCycle,
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedSchema(v) => write!(f, "unsupported schema_version {v}; expected 1"),
            Self::EmptyBatchId => write!(f, "batch_id must not be empty"),
            Self::InvalidBatchId(id) => write!(f, "batch_id must be a safe slug: {id}"),
            Self::EmptyCandidateId => write!(f, "candidate id must not be empty"),
            Self::InvalidCandidateId(id) => write!(f, "candidate id must be a safe slug: {id}"),
            Self::InvalidBranch(branch) => write!(f, "invalid target branch name: {branch}"),
            Self::DuplicateDependency {
                candidate,
                dependency,
            } => write!(f, "{candidate} repeats dependency {dependency}"),
            Self::DuplicateCandidateId(id) => write!(f, "duplicate candidate id: {id}"),
            Self::InvalidRepository(repo) => write!(f, "repository must be owner/name: {repo}"),
            Self::InvalidPullRequest(id) => {
                write!(f, "pull_request must be greater than zero for {id}")
            }
            Self::InvalidSha { candidate, field } => write!(
                f,
                "{field} must be a 40-character hexadecimal SHA for {candidate}"
            ),
            Self::DuplicateRepositoryPr(key) => {
                write!(f, "duplicate repository/pull-request pair: {key}")
            }
            Self::UnknownDependency {
                candidate,
                dependency,
            } => write!(f, "{candidate} depends on unknown candidate {dependency}"),
            Self::SelfDependency(id) => write!(f, "{id} cannot depend on itself"),
            Self::DependencyCycle => write!(f, "dependency graph contains a cycle"),
        }
    }
}

impl std::error::Error for ManifestError {}

impl Manifest {
    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.schema_version != 1 {
            return Err(ManifestError::UnsupportedSchema(self.schema_version));
        }
        if self.batch_id.trim().is_empty() {
            return Err(ManifestError::EmptyBatchId);
        }
        if !safe_slug(&self.batch_id) {
            return Err(ManifestError::InvalidBatchId(self.batch_id.clone()));
        }

        let mut ids = HashSet::new();
        let mut prs = HashSet::new();

        for candidate in &self.candidates {
            if candidate.id.trim().is_empty() {
                return Err(ManifestError::EmptyCandidateId);
            }
            if !safe_slug(&candidate.id) {
                return Err(ManifestError::InvalidCandidateId(candidate.id.clone()));
            }
            if !ids.insert(candidate.id.clone()) {
                return Err(ManifestError::DuplicateCandidateId(candidate.id.clone()));
            }
            let parts: Vec<&str> = candidate.repository.split('/').collect();
            if parts.len() != 2 || parts.iter().any(|part| !safe_slug(part)) {
                return Err(ManifestError::InvalidRepository(
                    candidate.repository.clone(),
                ));
            }
            if !safe_branch_name(&candidate.base_branch) {
                return Err(ManifestError::InvalidBranch(candidate.base_branch.clone()));
            }
            if candidate.pull_request == 0 {
                return Err(ManifestError::InvalidPullRequest(candidate.id.clone()));
            }
            for (field, value) in [
                ("base_sha", &candidate.base_sha),
                ("head_sha", &candidate.head_sha),
            ] {
                if value.len() != 40 || !value.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(ManifestError::InvalidSha {
                        candidate: candidate.id.clone(),
                        field,
                    });
                }
            }
            let key = format!("{}#{}", candidate.repository, candidate.pull_request);
            if !prs.insert(key.clone()) {
                return Err(ManifestError::DuplicateRepositoryPr(key));
            }
        }

        for candidate in &self.candidates {
            let mut unique_dependencies = HashSet::new();
            for dependency in &candidate.depends_on {
                if !unique_dependencies.insert(dependency) {
                    return Err(ManifestError::DuplicateDependency {
                        candidate: candidate.id.clone(),
                        dependency: dependency.to_string(),
                    });
                }
                if dependency == &candidate.id {
                    return Err(ManifestError::SelfDependency(candidate.id.clone()));
                }
                if !ids.contains(dependency) {
                    return Err(ManifestError::UnknownDependency {
                        candidate: candidate.id.clone(),
                        dependency: dependency.to_string(),
                    });
                }
            }
        }

        self.topological_order().map(|_| ())
    }

    /// Returns a deterministic topological order. Independent candidates are
    /// ordered lexicographically by candidate id for reproducible plans.
    pub fn topological_order(&self) -> Result<Vec<String>, ManifestError> {
        let by_id: HashMap<&str, &Candidate> =
            self.candidates.iter().map(|c| (c.id.as_str(), c)).collect();
        let mut remaining: HashMap<String, usize> = self
            .candidates
            .iter()
            .map(|c| (c.id.clone(), c.depends_on.len()))
            .collect();
        let mut dependents: HashMap<&str, Vec<&str>> = HashMap::new();

        for candidate in &self.candidates {
            for dependency in &candidate.depends_on {
                dependents
                    .entry(dependency.as_str())
                    .or_default()
                    .push(candidate.id.as_str());
            }
        }

        let mut ready: Vec<String> = remaining
            .iter()
            .filter(|(_, count)| **count == 0)
            .map(|(id, _)| id.clone())
            .collect();
        ready.sort();
        let mut ordered = Vec::with_capacity(self.candidates.len());

        while !ready.is_empty() {
            let id = ready.remove(0);
            ordered.push(id.clone());
            if let Some(children) = dependents.get(id.as_str()) {
                for child in children {
                    if let Some(count) = remaining.get_mut(*child) {
                        *count -= 1;
                        if *count == 0 {
                            ready.push((*child).to_string());
                        }
                    }
                }
                ready.sort();
            }
        }

        if ordered.len() != by_id.len() {
            return Err(ManifestError::DependencyCycle);
        }
        Ok(ordered)
    }

    pub fn repository_refs(&self) -> Vec<RepositoryRef> {
        let mut refs: Vec<_> = self
            .candidates
            .iter()
            .map(|candidate| RepositoryRef {
                repository: candidate.repository.clone(),
                pull_request: candidate.pull_request,
                head_sha: candidate.head_sha.clone(),
            })
            .collect();
        refs.sort_by(|a, b| (&a.repository, a.pull_request).cmp(&(&b.repository, b.pull_request)));
        refs
    }
}

fn safe_slug(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        && !value.contains("..")
        && !value.ends_with('.')
        && !value.ends_with(".lock")
}

fn safe_branch_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && !value.starts_with('/')
        && !value.ends_with('/')
        && !value.contains("//")
        && !value.contains("..")
        && !value.contains("@{")
        && value.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with('.')
                && !part.ends_with(".lock")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        })
}
