//! Canonical local scheduler admission. Not an evidence verifier or promotion API.
use atto_integration_core::ChangeCandidate;
use atto_scheduler_sqlite_candidate::{Candidate, Scheduler};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// Must be supplied by a trusted provider collector; this module does not authenticate it.
#[derive(Debug, Clone)]
pub struct RepositoryIdentity {
    pub name: String,
    pub provider_id: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum AdmissionError {
    #[error("invalid scheduler batch identity or dependency graph")]
    InvalidBatch,
    #[error("local scheduler: {0}")]
    Storage(String),
}

pub struct LocalAdmission {
    batch_digest: [u8; 32],
    ids: BTreeMap<String, i64>,
    rows: Vec<Candidate>,
}

impl LocalAdmission {
    pub fn batch_digest(&self) -> [u8; 32] {
        self.batch_digest
    }

    pub fn manifest_for(&self, id: &str) -> Option<[u8; 32]> {
        let numeric = self.ids.get(id)?;
        self.rows
            .iter()
            .find(|row| row.id == *numeric)
            .map(|row| row.manifest)
    }

    pub fn local_id(&self, id: &str) -> Option<i64> {
        self.ids.get(id).copied()
    }

    /// Creates a fixture scheduler only; local completion does not authorize remote promotion.
    pub fn create_local_scheduler(
        &self,
        path: impl AsRef<Path>,
    ) -> Result<Scheduler, AdmissionError> {
        Scheduler::create(path, &self.rows).map_err(|err| AdmissionError::Storage(err.to_string()))
    }
}

fn canonical_name(name: &str) -> bool {
    let mut parts = name.split('/');
    let valid = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(&c))
    };
    matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None) if valid(a) && valid(b))
}

fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        && s.bytes().any(|c| c != b'0')
}

fn label(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(char::is_control)
}

fn unique_labels(values: &[String]) -> bool {
    values.iter().all(|v| label(v)) && values.iter().collect::<BTreeSet<_>>().len() == values.len()
}

fn num(h: &mut Sha256, n: u64) {
    h.update(n.to_be_bytes());
}

fn field(h: &mut Sha256, s: &str) {
    num(h, s.len() as u64);
    h.update(s.as_bytes());
}

fn set(h: &mut Sha256, values: &[String]) {
    let mut ordered: Vec<_> = values.iter().collect();
    ordered.sort_unstable();
    num(h, ordered.len() as u64);
    for v in ordered {
        field(h, v);
    }
}

/// The entire sorted batch is committed to every row digest, including transitive dependencies.
/// Repository names are canonical lowercase and map bijectively to numeric provider identities.
/// All dependencies must be present in the batch. No implicit external completion is accepted.
pub fn prepare_local_admission(
    items: &[ChangeCandidate],
    repositories: &[RepositoryIdentity],
) -> Result<LocalAdmission, AdmissionError> {
    let invalid = AdmissionError::InvalidBatch;
    if items.is_empty() || items.len() > 15 {
        return Err(invalid);
    }
    let mut repo_ids = BTreeMap::new();
    let mut seen_repo_ids = BTreeSet::new();
    for repo in repositories {
        if !canonical_name(&repo.name)
            || repo.provider_id <= 0
            || repo_ids
                .insert(repo.name.as_str(), repo.provider_id)
                .is_some()
            || !seen_repo_ids.insert(repo.provider_id)
        {
            return Err(AdmissionError::InvalidBatch);
        }
    }
    let mut ordered: Vec<_> = items.iter().collect();
    ordered.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    let mut ids = BTreeMap::new();
    let mut prs = BTreeSet::new();
    let mut used_repos = BTreeSet::new();
    for (index, c) in ordered.iter().enumerate() {
        let repository = *repo_ids
            .get(c.repository.as_str())
            .ok_or(AdmissionError::InvalidBatch)?;
        if c.validate().is_err()
            || !label(&c.id)
            || !oid(&c.base_sha)
            || !oid(&c.head_sha)
            || c.base_sha.len() != c.head_sha.len()
            || !unique_labels(&c.depends_on)
            || !unique_labels(&c.changed_paths)
            || !unique_labels(&c.required_backends)
            || ids.insert(c.id.clone(), (index + 1) as i64).is_some()
            || !prs.insert((repository, c.pull_request))
        {
            return Err(AdmissionError::InvalidBatch);
        }
        used_repos.insert(repository);
    }
    if used_repos.len() != repo_ids.len() {
        return Err(AdmissionError::InvalidBatch);
    }
    let mut remaining = BTreeMap::<&str, BTreeSet<&str>>::new();
    for c in &ordered {
        if c.depends_on
            .iter()
            .any(|p| p == &c.id || !ids.contains_key(p))
        {
            return Err(AdmissionError::InvalidBatch);
        }
        remaining.insert(
            c.id.as_str(),
            c.depends_on.iter().map(String::as_str).collect(),
        );
    }
    while !remaining.is_empty() {
        let ready: BTreeSet<_> = remaining
            .iter()
            .filter_map(|(id, ps)| ps.is_empty().then_some(*id))
            .collect();
        if ready.is_empty() {
            return Err(AdmissionError::InvalidBatch);
        }
        remaining.retain(|id, ps| {
            ps.retain(|p| !ready.contains(p));
            !ready.contains(id)
        });
    }
    let mut h = Sha256::new();
    h.update(b"atto-scheduler-batch-v1\0");
    num(&mut h, ordered.len() as u64);
    for c in &ordered {
        field(&mut h, &c.id);
        field(&mut h, &c.repository);
        num(&mut h, repo_ids[c.repository.as_str()] as u64);
        num(&mut h, c.pull_request);
        field(&mut h, &c.base_sha);
        field(&mut h, &c.head_sha);
        set(&mut h, &c.depends_on);
        set(&mut h, &c.changed_paths);
        set(&mut h, &c.required_backends);
    }
    let batch_digest: [u8; 32] = h.finalize().into();
    let rows = ordered
        .iter()
        .map(|c| {
            let mut h = Sha256::new();
            h.update(b"atto-scheduler-candidate-v1\0");
            h.update(batch_digest);
            field(&mut h, &c.id);
            let mut parents: Vec<_> = c.depends_on.iter().map(|p| ids[p]).collect();
            parents.sort_unstable();
            Candidate {
                id: ids[&c.id],
                repository: repo_ids[c.repository.as_str()],
                manifest: h.finalize().into(),
                parents,
            }
        })
        .collect();
    Ok(LocalAdmission {
        batch_digest,
        ids,
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use atto_scheduler_sqlite_candidate::FixtureVerdict;

    fn sample() -> (Vec<ChangeCandidate>, Vec<RepositoryIdentity>) {
        let a = ChangeCandidate {
            id: "a".into(),
            repository: "atto-lang/atto-source.rs".into(),
            pull_request: 7,
            base_sha: "a".repeat(40),
            head_sha: "b".repeat(40),
            depends_on: vec![],
            changed_paths: vec!["src/b".into(), "src/a".into()],
            required_backends: vec!["rs".into(), "llvm".into()],
        };
        let b = ChangeCandidate {
            id: "b".into(),
            repository: "atto-lang/atto-source.llvm".into(),
            pull_request: 8,
            base_sha: "c".repeat(40),
            head_sha: "d".repeat(40),
            depends_on: vec!["a".into()],
            changed_paths: vec!["src/c".into()],
            required_backends: vec!["llvm".into()],
        };
        let repos = vec![
            RepositoryIdentity {
                name: a.repository.clone(),
                provider_id: 10,
            },
            RepositoryIdentity {
                name: b.repository.clone(),
                provider_id: 11,
            },
        ];
        (vec![a, b], repos)
    }

    fn hex(bytes: [u8; 32]) -> String {
        bytes
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join("")
    }

    #[test]
    fn golden_vectors_and_permutations() {
        let (mut items, mut repos) = sample();
        let first = prepare_local_admission(&items, &repos).unwrap();
        assert_eq!(
            hex(first.batch_digest()),
            "a91509b368a11a38b0258ee03e38d75b9b1d141b01e8b0aa1c5526d781c1b597"
        );
        assert_eq!(
            hex(first.manifest_for("a").unwrap()),
            "58af26b73470d1d857067d97712ff32cba3923eccbb7a2d89f17e25f9ffee54e"
        );
        assert_eq!(
            hex(first.manifest_for("b").unwrap()),
            "b50227bcbf8c1b36b5a9ac956d08e50ff8a69deaadb3c0a68077aecdf8d29949"
        );
        items[0].changed_paths.reverse();
        items[0].required_backends.reverse();
        items.reverse();
        repos.reverse();
        let second = prepare_local_admission(&items, &repos).unwrap();
        assert_eq!(first.batch_digest(), second.batch_digest());
        assert_eq!(first.local_id("a"), second.local_id("a"));
        assert_eq!(first.manifest_for("b"), second.manifest_for("b"));
        items[1].head_sha = "e".repeat(40);
        let changed = prepare_local_admission(&items, &repos).unwrap();
        assert_ne!(first.manifest_for("b"), changed.manifest_for("b"));
    }

    #[test]
    fn rejects_alias_cycle_and_stale_identity() {
        let (mut items, mut repos) = sample();
        repos[1].provider_id = 10;
        assert!(prepare_local_admission(&items, &repos).is_err());
        repos[1].provider_id = 11;
        items[0].depends_on = vec!["b".into()];
        assert!(prepare_local_admission(&items, &repos).is_err());
        items[0].depends_on.clear();
        items[0].head_sha = "0".repeat(40);
        assert!(prepare_local_admission(&items, &repos).is_err());
    }

    #[test]
    fn scheduler_uses_bound_manifest_and_dependency() {
        let (items, repos) = sample();
        let plan = prepare_local_admission(&items, &repos).unwrap();
        let mut db = plan.create_local_scheduler(":memory:").unwrap();
        let a = plan.local_id("a").unwrap();
        let b = plan.local_id("b").unwrap();
        assert!(db.acquire(b, "w", 2).unwrap().is_none());
        let lease = db.acquire(a, "w", 2).unwrap().unwrap();
        assert_eq!(
            lease.manifest.as_slice(),
            &plan.manifest_for("a").unwrap()[..]
        );
        db.settle_fixture(&lease, FixtureVerdict::Pass).unwrap();
        assert!(db.acquire(b, "w", 2).unwrap().is_some());
    }
}
