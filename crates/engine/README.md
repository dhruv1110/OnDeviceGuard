# ondevice-guard-core

Pure Rust deterministic text checks with explicit per-rule coverage and redaction.

```rust
use ondevice_guard_core::{Action, Error, GuardEngine, Limits, Policy, Status};
async fn check(input: &str) -> Result<(), Error> {
    let engine = GuardEngine::new(Limits::default())?;
    let snapshot = engine.capture_text(input)?;
    let policy = engine.validate_policy(Policy::default())?;
    let job = engine.start_text(&snapshot, policy)?;
    let result = job.completion().await?;
    if result.status == Status::Complete && result.action == Action::Redact {
        let approved_copy = job.read_redacted_text()?;
        // Hand off this exact copy according to application policy.
        drop(approved_copy);
    }
    job.release(); snapshot.release(); engine.close().await;
    Ok(())
}
```

The engine owns a bounded worker; use any compatible future executor. Admission
returns a handle before completion. Call cancel explicitly when needed.
Only complete/redact results expose a transformed artifact. Incomplete required
coverage produces needsReview/block. Complete means the configured rules ran,
not that all sensitive data was found. Spans are half-open original UTF-8/UTF-16
ranges conservatively expanded to graphemes.

Built-ins: Luhn card candidates, IBAN structures for AT/BE/CH/DE/DK/ES/FI/FR/GB/IE/IT/LU/NL/NO/PL/PT/SE,
US SSN structures, selected GitHub PAT shapes and base64-shaped PEM private-key
blocks. No issuance/credential validation. Custom Rust regex rules are supported.
Email, names, addresses, phone numbers and arbitrary secrets are not covered by
the default policy. Models, OCR, images and streaming are not implemented.

Defaults: 256 KiB input, 1 MiB normalized view, 4096 findings, 8 snapshots/1 MiB
retained originals, 1 active + 4 queued jobs, 64 unreleased jobs and a one-second
cooperative deadline including queue wait. These are not hard real-time or total
process-memory guarantees. Zeroization is best effort; caller/FFI copies may
persist. Runtime diagnostics contain aggregate metadata, not text or hashes.

Project source is MIT OR Apache-2.0. Dependencies retain their own licenses.
