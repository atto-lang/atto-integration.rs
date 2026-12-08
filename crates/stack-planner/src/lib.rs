//! Conservative batches: no dependency pair or overlapping paths in one batch.
use atto_integration_core::ChangeCandidate;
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
    #[error("invalid candidate {candidate}: {reason}")]
    InvalidCandidate { candidate: String, reason: String },
}
pub fn plan_batches(items: &[ChangeCandidate]) -> Result<Vec<IntegrationBatch>, PlannerError> {
    for c in items {
        c.validate().map_err(|e| PlannerError::InvalidCandidate {
            candidate: c.id.clone(),
            reason: e.to_string(),
        })?;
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
            if !dependency_pair && batch.touched_paths.is_disjoint(&paths) {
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
    fn separates_overlapping_paths() {
        let b = plan_batches(&[c("a", "lib.rs", &[]), c("b", "lib.rs", &[])]).unwrap();
        assert_eq!(b.len(), 2);
    }
    #[test]
    fn dependencies_are_separate_batches() {
        let b = plan_batches(&[c("a", "a.rs", &[]), c("b", "b.rs", &["a"])]).unwrap();
        assert_eq!(b.len(), 2);
    }
}
