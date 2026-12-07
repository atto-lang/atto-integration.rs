//! Deterministic planning, GitHub integration, and qualification primitives
//! for the AttoLang integration train.

pub mod adapters;
pub mod evidence;
pub mod github;
pub mod manifest;
pub mod planner;
pub mod sqlite;

pub use evidence::{CheckReceipt, EvidenceLedger, EvidenceOutcome, PromotionGate};
pub use manifest::{Candidate, Manifest, ManifestError, RepositoryRef};
pub use planner::{plan_batches, Plan, PlanError};
