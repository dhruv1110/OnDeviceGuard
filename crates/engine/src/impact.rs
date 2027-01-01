//! In-memory, per-engine counts. No caller-controlled keys or event history.
use crate::{Action, EvaluationResult, Status};
use serde::Serialize;

/// Coherent snapshot of local activity since engine creation. Counts operations,
/// not people or successful submissions. Previews and workflow subchecks are excluded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImpactMetrics {
    /// Text evaluations with complete status, including clean results.
    pub texts_evaluated: u64,
    /// Complete evaluations with at least one finding or a non-allow decision.
    pub texts_flagged: u64,
    /// Individual findings in complete evaluations, including overlapping rules.
    pub findings: u64,
    /// Complete evaluations whose final action was warn.
    pub warnings_issued: u64,
    /// Complete evaluations whose final action was redact, even if unread.
    pub redact_decisions: u64,
    /// Complete evaluations whose final action was block.
    pub block_decisions: u64,
    /// Complete evaluations whose final action was needs review.
    pub review_decisions: u64,
    /// Evaluations whose transformed copy was read successfully at least once.
    pub texts_redacted: u64,
    /// Merged spans replaced in those copies, counted once per evaluation.
    pub redactions_performed: u64,
    /// Terminal text checks with incomplete coverage or an expired deadline.
    pub incomplete_evaluations: u64,
    /// Text checks where cancellation won before a terminal result.
    pub canceled_evaluations: u64,
    /// Text checks ending in internal failure.
    pub failed_evaluations: u64,
    /// Streams that finished without a hold, counted once per stream.
    pub streams_finished: u64,
    /// Streams that terminated on a hold, excluding explicit cancellation.
    pub streams_held: u64,
    /// Merged spans replaced in emitted chunks, even before a later hold.
    pub stream_redactions: u64,
    /// Successful JSON protection calls, including unchanged documents.
    pub json_documents_checked: u64,
    /// Successful JSON calls that replaced at least one value.
    pub json_documents_redacted: u64,
    /// JSON values replaced across successful document transformations.
    pub json_values_redacted: u64,
    /// Successful alias transformations that replaced at least one span.
    pub texts_pseudonymized: u64,
}

// Keep values representable on signed 64-bit mobile transports.
pub(crate) fn add(counter: &mut u64, n: usize) {
    *counter = counter.saturating_add(n as u64).min(i64::MAX as u64);
}

impl ImpactMetrics {
    pub(crate) fn record(&mut self, report: &EvaluationResult<String>) {
        match report.status {
            Status::Canceled => add(&mut self.canceled_evaluations, 1),
            Status::Failed => add(&mut self.failed_evaluations, 1),
            Status::Incomplete => add(&mut self.incomplete_evaluations, 1),
            Status::Complete => {
                add(&mut self.texts_evaluated, 1);
                if !report.findings.is_empty() || report.action != Action::Allow {
                    add(&mut self.texts_flagged, 1);
                }
                add(&mut self.findings, report.findings.len());
                match report.action {
                    Action::Allow => (),
                    Action::Warn => add(&mut self.warnings_issued, 1),
                    Action::Redact => add(&mut self.redact_decisions, 1),
                    Action::Block => add(&mut self.block_decisions, 1),
                    Action::NeedsReview => add(&mut self.review_decisions, 1),
                }
            }
        }
    }
}
