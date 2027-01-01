#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Local deterministic text redaction. No network, model runtime, or telemetry dependency.
//! Results describe the selected pattern coverage, not all possible sensitive information.
//!
//! Use any compatible executor. Keep error-producing work inside a scope whose
//! outcome is saved, then await shutdown before returning that outcome. Rust drops
//! the scope's owned references on error; shutdown also cancels admitted work.
//!
//! ```
//! use ondevice_guard_core::{Action, Error, GuardEngine, Limits, Policy, Status};
//!
//! async fn redacted_copy(input: &str) -> Result<Option<String>, Error> {
//!     let engine = GuardEngine::new(Limits::default())?;
//!     let outcome = async {
//!         let policy = engine.validate_policy(Policy::default())?;
//!         let snapshot = engine.capture_text(input)?;
//!         let job = engine.start_text(&snapshot, policy)?;
//!         let result = job.completion().await?;
//!         let copy = if result.status == Status::Complete && result.action == Action::Redact {
//!             Some(job.read_redacted_text()?)
//!         } else {
//!             // The application must explicitly handle all other decisions.
//!             None
//!         };
//!         job.release();
//!         snapshot.release();
//!         Ok(copy)
//!     }.await;
//!     engine.close().await;
//!     outcome
//! }
//! # fn wait<F: std::future::Future>(future: F) -> F::Output {
//! #     use std::sync::Arc;
//! #     use std::task::{Context, Poll, Wake, Waker};
//! #     struct Signal(std::thread::Thread);
//! #     impl Wake for Signal {
//! #         fn wake(self: Arc<Self>) { self.0.unpark(); }
//! #         fn wake_by_ref(self: &Arc<Self>) { self.0.unpark(); }
//! #     }
//! #     let waker = Waker::from(Arc::new(Signal(std::thread::current())));
//! #     let mut context = Context::from_waker(&waker);
//! #     let mut future = std::pin::pin!(future);
//! #     loop {
//! #         if let Poll::Ready(result) = future.as_mut().poll(&mut context) { return result; }
//! #         std::thread::park();
//! #     }
//! # }
//! # fn main() -> Result<(), Error> {
//! assert_eq!(wait(redacted_copy("Card 4111111111111111"))?,
//!            Some("Card [REDACTED_PAYMENT_CARD]".to_owned()));
//! // Error paths also finish shutdown before returning.
//! assert_eq!(wait(redacted_copy(&"x".repeat(262_145))), Err(Error::InputTooLarge));
//! # Ok(())
//! # }
//! ```
mod cascade;
mod detectors;
mod developer_notice;
mod engine;
mod impact;
pub use impact::ImpactMetrics;
mod escalation;
mod normalize;
pub mod packs;
mod stream;
mod types;
mod workflow;
pub use cascade::CompactModel;
pub use detectors::{luhn, valid_iban, valid_ssn};
pub use developer_notice::take_developer_notice;
pub use engine::{
    CloseFuture, Diagnostics, EscalationFuture, EvaluationHandle, GuardEngine, ResultFuture,
    TextSnapshot,
};
pub use escalation::{
    AdapterFailureReason, AdapterProfile, CategoryPolicy, CategoryVerdict,
    DEFAULT_MAX_PENDING_ESCALATIONS, EscalationCancelToken, EscalationRequest, EscalationTrigger,
    EscalationVerdict, MAX_ESCALATION_VERDICT_BYTES, MAX_PENDING_ESCALATIONS_LIMIT,
    SafetyRefusalBehavior, SemanticCategory, SemanticEscalationRule, SubmitAck,
};
pub use normalize::{normalize_allowlist_term, normalize_lexicon_term};
pub use packs::{
    ExecutionPlan, LexiconMatchMode, MAX_LEXICON_TERM_BYTES, MAX_LEXICON_TERMS_PER_RULE,
    MAX_POLICY_LEXICON_BYTES, ValidatedPolicy,
};
pub use stream::{
    StreamConfig, StreamEmitMode, StreamFinal, StreamSession, StreamStep, UnboundedCustomMode,
};
pub use types::*;
pub use workflow::{Comparison, Workflow};
