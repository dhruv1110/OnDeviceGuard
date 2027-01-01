# ondevice-guard-core

Pure Rust deterministic text checks with explicit per-rule coverage and redaction.

Version 0.2.0 is the first stable release of the deterministic SDK. Use
`ondevice-guard-core = "=0.2.0"` for an exact Cargo pin.
[Migration notes](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/NEXT_RELEASE.md)
cover the new trigger, result fields and opt-in packs. Use `packs::ids::MODERATION_PROFANITY_LITE_EN_V2`
for the experimental built-in spelling model on full snapshots. A contextual
semantic check requires a caller-supplied model.

The two English Lite revisions share a budget of 12,567 bytes of static
model data. In a [208-message synthetic comparison](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/BENCHMARKS.md#english-lite-classifier),
v2 caught 78 of 88 positives, up from 51, and reduced false flags from 17
to 8 among 120 benign messages.

## Guard a submission

Choose explicit pack versions and reuse one session per workflow. In this example,
`enqueue` receives the checked original only when the complete result is clean.
A match returns `Ok(false)` and leaves the text for the user to correct. Keep the
submission on hold on every error.

```rust
use ondevice_guard_core::{Error, GuardEngine, packs::ids};

async fn submit_support(
    engine: &GuardEngine, text: &str, enqueue: impl FnOnce(&str)
) -> Result<bool, Error> {
    let session = engine.text_session(&[ids::CONTACT_ALL_V1, ids::CREDENTIALS_ALL_V1])?;
    Ok(session.submit(text, enqueue).await?.is_some())
}
```

The engine owner must call `engine.close().await` on every exit path. For
managed reports use `session.evaluate(text).await`. For explicit cancellation
use `session.start(text)?`, await `job.report()` and release the job.
See the [pack guide](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/PACKS.md).

## Review a redacted copy

This separate low-level example uses the original five checks. It returns a copy
only for a completed redaction. For example, `Card 4111 1111 1111 1111` becomes
`Card [REDACTED_PAYMENT_CARD]`. A clean input returns `None`.

```rust
use ondevice_guard_core::{Action, Error, GuardEngine, Limits, Policy, Status};
async fn redacted_copy(input: &str) -> Result<Option<String>, Error> {
    let engine = GuardEngine::new(Limits::default())?;
    // Save the outcome so every error path still awaits shutdown. Rust drops
    // owned references created inside this scope when it returns early.
    let outcome = async {
        let policy = engine.validate_policy(Policy::default())?;
        let snapshot = engine.capture_text(input)?;
        let job = engine.start_text(&snapshot, policy)?;
        let result = job.completion().await?;
        let copy = if result.status == Status::Complete && result.action == Action::Redact {
            Some(job.read_redacted_text()?)
        } else {
            // The application must explicitly handle all other decisions.
            None
        };
        job.release();
        snapshot.release();
        Ok(copy)
    }.await;
    engine.close().await;
    outcome
}
```

The engine owns a bounded worker; use any compatible future executor. Admission
returns a handle before completion. Call cancel explicitly when needed.
Only complete/redact results expose a transformed artifact. Incomplete required
coverage produces needsReview/block. Complete means the configured rules ran,
not that all sensitive data was found. Spans are half-open original UTF-8/UTF-16
ranges conservatively expanded to graphemes.

## Default coverage and limits

The default policy covers Luhn card candidates, IBAN structures for AT/BE/CH/DE/DK/ES/FI/FR/GB/IE/IT/LU/NL/NO/PL/PT/SE,
US SSN structures, selected GitHub PAT shapes and base64-shaped PEM private-key
blocks. No issuance/credential validation. Custom Rust regex rules are supported.
Email, names, addresses, phone numbers and arbitrary secrets are not covered by
the default policy. Streaming requires a compatible pack. English Lite needs
a complete text snapshot. OCR and image inputs are unsupported.

Defaults: 256 KiB input, 1 MiB normalized view, 4096 findings, 8 snapshots/1 MiB
retained originals, 1 active + 4 queued jobs, 64 unreleased jobs and a one-second
cooperative deadline including queue wait. These are not hard real-time or total
process-memory guarantees. Zeroization is best effort; caller/FFI copies may
persist. Runtime diagnostics contain aggregate metadata, not text or hashes. Results and
policy specifications echo caller-supplied policy/rule labels and can contain caller
data; do not treat them as equivalent to diagnostics.

## Contributing

The core modules are `types` (public contract and bounds), `detectors`
(checksum and candidate primitives), `packs` (registry, policy compiler and
scanners), `normalize` (detector views and indexed
original offsets), and `engine` (admission, worker, cancellation, artifacts and
shutdown). The bindings crate converts types and owns no detector or policy logic.
Original grapheme/UTF-16 boundaries are indexed lazily once per evaluation when
an original-text finding needs them; this uses at most one boundary per input byte
plus the initial boundary. Normalized-only findings do not build that index.

Before contributing, run `tools/cargo.sh fmt --all -- --check`,
`tools/cargo.sh clippy --workspace --all-targets --locked -- -D warnings`,
`tools/cargo.sh test --workspace --locked`, and
`RUSTDOCFLAGS="-D warnings" tools/cargo.sh doc --workspace --no-deps --locked`.
Public API docs and the executable lifecycle example are checked with the tests.
Use synthetic inputs for regressions and preserve existing wire reason tokens,
original offsets, bounds, artifact gating, and callback notifications outside locks.

Project source is MIT OR Apache-2.0. Dependencies retain their own licenses.
