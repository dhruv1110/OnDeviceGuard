#![forbid(unsafe_code)]
//! Local deterministic text redaction. No network, model runtime, or telemetry dependency.
//! Results describe the selected pattern coverage, not all possible sensitive information.
mod detectors;
mod engine;
mod normalize;
mod types;
pub use detectors::{ValidatedPolicy, luhn, valid_iban, valid_ssn};
pub use engine::{
    CloseFuture, Diagnostics, EvaluationHandle, GuardEngine, ResultFuture, TextSnapshot,
};
pub use types::*;
