use crate::manifest::{Manifest, ManifestError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub batch_id: String,
    pub ordered_candidate_ids: Vec<String>,
    pub batches: Vec<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    InvalidBatchSize,
    BatchSizeTooLarge(usize),
    Manifest(ManifestError),
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidBatchSize => write!(f, "batch size must be greater than zero"),
            Self::BatchSizeTooLarge(size) => {
                write!(f, "batch size {size} exceeds the maximum of 15")
            }
            Self::Manifest(error) => write!(f, "invalid manifest: {error}"),
        }
    }
}

impl std::error::Error for PlanError {}

impl From<ManifestError> for PlanError {
    fn from(value: ManifestError) -> Self {
        Self::Manifest(value)
    }
}

/// Produce deterministic, dependency-respecting chunks.
///
/// A chunk is a planning unit, not permission to merge candidates in parallel.
/// Cross-candidate compatibility and combined CI must be established before
/// the chunk is promoted.
pub fn plan_batches(manifest: &Manifest, batch_size: usize) -> Result<Plan, PlanError> {
    if batch_size == 0 {
        return Err(PlanError::InvalidBatchSize);
    }
    if batch_size > 15 {
        return Err(PlanError::BatchSizeTooLarge(batch_size));
    }
    manifest.validate()?;
    let ordered_candidate_ids = manifest.topological_order()?;
    let batches = ordered_candidate_ids
        .chunks(batch_size)
        .map(|c| c.to_vec())
        .collect();

    Ok(Plan {
        batch_id: manifest.batch_id.clone(),
        ordered_candidate_ids,
        batches,
    })
}
