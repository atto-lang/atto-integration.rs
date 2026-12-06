//! Deterministic planning and qualification primitives for the AttoLang
//! integration train.
//!
//! Remote GitHub operations are expressed as adapter traits. Implementations
//! must enforce the exact-head and evidence rules in docs/evidence-contract.md.

pub mod adapters;
pub mod evidence;
pub mod manifest;
pub mod planner;

pub use evidence::{CheckReceipt, EvidenceLedger, EvidenceOutcome, PromotionGate};
pub use manifest::{Candidate, Manifest, ManifestError, RepositoryRef};
pub use planner::{plan_batches, Plan, PlanError};
