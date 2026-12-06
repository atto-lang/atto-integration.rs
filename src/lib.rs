//! Deterministic planning primitives for the AttoLang integration train.
//!
//! This crate does not perform GitHub mutations. Remote orchestration must use
//! the exact-head and evidence rules documented in docs/evidence-contract.md.

pub mod manifest;
pub mod planner;

pub use manifest::{Candidate, Manifest, ManifestError, RepositoryRef};
pub use planner::{plan_batches, Plan, PlanError};
