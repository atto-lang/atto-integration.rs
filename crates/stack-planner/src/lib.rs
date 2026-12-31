//! Conservative batches: no dependency pair or overlapping paths in one batch.
use atto_integration_core::{changed_paths_overlap, valid_path_inventory, ChangeCandidate};
use dependency_graph::{topological_order, GraphError};
use std::collections::BTreeSet;
use thiserror::Error;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrationBatch {
    pub index: usize,
    pub candidate_ids: Vec<String>,
    pub touched_paths: BTreeSet<String>,
}
#[derive(Debug, Error)]
pub enum PlannerError {
    #[error(transparent)]
    Graph(#[from] GraphError),
    #[error("no confirmed failure identities supplied")]
    EmptyFailures,
    #[error("unknown or repeated confirmed failure: {0}")]
    InvalidFailure(String),
    #[error("invalid candidate {candidate}: {reason}")]
    InvalidCandidate { candidate: String, reason: String },
}
pub fn plan_batches(items: &[ChangeCandidate]) -> Result<Vec<IntegrationBatch>, PlannerError> {
    for c in items {
        c.validate().map_err(|e| PlannerError::InvalidCandidate {
            candidate: c.id.clone(),
            reason: e.to_string(),
        })?;
        if !valid_path_inventory(&c.changed_paths) {
            return Err(PlannerError::InvalidCandidate {
                candidate: c.id.clone(),
                reason: "invalid or empty path inventory".into(),
            });
        }
    }
    let order = topological_order(items)?;
    let map: std::collections::BTreeMap<_, _> = items.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut batches: Vec<IntegrationBatch> = Vec::new();
    for id in order {
        let c = map[id.as_str()];
        let paths: BTreeSet<String> = c.changed_paths.iter().cloned().collect();
        let mut placed = false;
        if let Some(batch) = batches.last_mut() {
            let dependency_pair = batch.candidate_ids.iter().any(|prior| {
                c.depends_on.contains(prior) || map[prior.as_str()].depends_on.contains(&c.id)
            });
            if batch.candidate_ids.len() < 15
                && !dependency_pair
                && !changed_paths_overlap(&batch.touched_paths, &c.changed_paths)
            {
                batch.candidate_ids.push(c.id.clone());
                batch.touched_paths.extend(paths.iter().cloned());
                placed = true;
            }
        }
        if !placed {
            batches.push(IntegrationBatch {
                index: batches.len(),
                candidate_ids: vec![c.id.clone()],
                touched_paths: paths,
            });
        }
    }
    Ok(batches)
}
/// A retry plan is advisory: every retry batch requires fresh exact-tree
/// qualification. A failed combined batch or a zero-step run is not evidence
/// that any individual member failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryPlan {
    pub confirmed_failures: BTreeSet<String>,
    pub dependency_blocked: BTreeSet<String>,
    pub retry_batches: Vec<IntegrationBatch>,
}

/// Exclude only explicitly confirmed failures and their transitive dependents.
/// Failure identities must refer to the caller's pinned candidate inventory.
/// This function does not authenticate receipts or authorize promotion.
pub fn isolate_confirmed_failures(
    items: &[ChangeCandidate],
    failed_ids: &[String],
) -> Result<RetryPlan, PlannerError> {
    // Validate even nodes that will be excluded, so bad graphs cannot hide.
    let _ = plan_batches(items)?;
    let order = topological_order(items)?;
    let map: std::collections::BTreeMap<_, _> = items.iter().map(|c| (c.id.as_str(), c)).collect();
    if failed_ids.is_empty() {
        return Err(PlannerError::EmptyFailures);
    }
    let mut confirmed = BTreeSet::new();
    for id in failed_ids {
        if !map.contains_key(id.as_str()) || !confirmed.insert(id.clone()) {
            return Err(PlannerError::InvalidFailure(id.clone()));
        }
    }
    let mut blocked = confirmed.clone();
    for id in order {
        if map[id.as_str()]
            .depends_on
            .iter()
            .any(|d| blocked.contains(d))
        {
            blocked.insert(id);
        }
    }
    let survivors: Vec<_> = items
        .iter()
        .filter(|c| !blocked.contains(&c.id))
        .cloned()
        .collect();
    let retry_batches = plan_batches(&survivors)?;
    Ok(RetryPlan {
        dependency_blocked: blocked.difference(&confirmed).cloned().collect(),
        confirmed_failures: confirmed,
        retry_batches,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(id: &str, path: &str, deps: &[&str]) -> ChangeCandidate {
        ChangeCandidate {
            id: id.into(),
            repository: "atto-lang/x".into(),
            pull_request: 1,
            base_sha: "a".repeat(40),
            head_sha: format!("{:0<40}", id),
            depends_on: deps.iter().map(|x| x.to_string()).collect(),
            changed_paths: vec![path.into()],
            required_backends: vec![],
        }
    }
    #[test]
    fn batches_independent_paths() {
        let b = plan_batches(&[c("a", "a.rs", &[]), c("b", "b.rs", &[])]).unwrap();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].candidate_ids.len(), 2);
    }
    #[test]
    fn separates_directory_file_overlaps_and_rename_sources() {
        for (a, b) in [("src", "src/lib.rs"), ("src/lib.rs", "src")] {
            assert_eq!(
                plan_batches(&[c("a", a, &[]), c("b", b, &[])])
                    .unwrap()
                    .len(),
                2
            );
        }
        let mut rename = c("a", "new.rs", &[]);
        rename.changed_paths.push("old.rs".into());
        assert_eq!(
            plan_batches(&[rename, c("b", "old.rs", &[])])
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            plan_batches(&[c("a", "src/a.rs", &[]), c("b", "src/b.rs", &[])])
                .unwrap()
                .len(),
            1
        );
        assert!(plan_batches(&[c("a", "a/../b", &[])]).is_err());
        let mut empty = c("a", "a", &[]);
        empty.changed_paths.clear();
        assert!(plan_batches(&[empty]).is_err());
    }
    #[test]
    fn separates_overlapping_paths() {
        let b = plan_batches(&[c("a", "lib.rs", &[]), c("b", "lib.rs", &[])]).unwrap();
        assert_eq!(b.len(), 2);
    }
    #[test]
    fn retry_preserves_independent_work_and_blocks_transitive_dependents() {
        let items = [
            c("a", "a.rs", &[]),
            c("b", "b.rs", &["a"]),
            c("c", "c.rs", &["b"]),
            c("d", "d.rs", &[]),
        ];
        let plan = isolate_confirmed_failures(&items, &["a".into()]).unwrap();
        assert_eq!(plan.confirmed_failures, BTreeSet::from(["a".into()]));
        assert_eq!(
            plan.dependency_blocked,
            BTreeSet::from(["b".into(), "c".into()])
        );
        assert_eq!(plan.retry_batches.len(), 1);
        assert_eq!(plan.retry_batches[0].candidate_ids, vec!["d"]);
    }
    #[test]
    fn retry_rejects_unknown_duplicate_or_missing_failure() {
        let items = [c("a", "a.rs", &[])];
        for ids in [vec![], vec!["z".into()], vec!["a".into(), "a".into()]] {
            assert!(isolate_confirmed_failures(&items, &ids).is_err());
        }
    }
    #[test]
    fn invalid_graph_cannot_hide_inside_quarantine() {
        let items = [c("a", "a.rs", &["b"]), c("b", "b.rs", &["a"])];
        assert!(isolate_confirmed_failures(&items, &["a".into()]).is_err());
    }
    #[test]
    fn all_failed_yields_no_retry_batches() {
        let items = [c("a", "a.rs", &[])];
        let plan = isolate_confirmed_failures(&items, &["a".into()]).unwrap();
        assert!(plan.retry_batches.is_empty());
    }
    #[test]
    fn batch_size_is_bounded() {
        let items: Vec<_> = (1..=16)
            .map(|i| {
                let id = format!("{i:x}");
                c(&id, &format!("{id}.rs"), &[])
            })
            .collect();
        let batches = plan_batches(&items).unwrap();
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].candidate_ids.len(), 15);
        assert_eq!(batches[1].candidate_ids.len(), 1);
    }
    #[test]
    fn dependencies_are_separate_batches() {
        let b = plan_batches(&[c("a", "a.rs", &[]), c("b", "b.rs", &["a"])]).unwrap();
        assert_eq!(b.len(), 2);
    }
}
