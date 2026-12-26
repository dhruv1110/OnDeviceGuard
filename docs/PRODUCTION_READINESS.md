# Production readiness

The first target is a support form or export flow that checks text locally
before saving. An application should be able to integrate this path, test it
offline, handle a failed check and upgrade its policy safely. The SDK is in
beta. The priorities below are engineering proposals. Revisit them after
observing integrations in real applications.

## Available to test from source

- [Whole-form submission](PACKS.md#submit-multiple-fields) checks the captured
  fields under one policy in Rust, Flutter, Swift and Kotlin. Supply the
  expected names separately. Only the callback may commit the checked values.
- Flutter service redactions share the bounded check queue. Session shutdown
  waits for pending captures and managed redaction or escalation jobs to
  release. A closing session suppresses late adapter handoffs.
- [Offline holdout checks](BENCHMARKS.md#screen-a-separate-evaluation-set)
  reject overlapping examples and report missed detections, false positives
  and unfinished checks separately.

## Next engineering work

| Priority | Deliverable | How to tell it works |
| --- | --- | --- |
| 1 | Repeatable mobile stress suite | Exercise simultaneous previews, saves, redactions, streams, cancellation, backgrounding and engine shutdown. Check zero unreleased jobs, retained snapshots and retained input bytes after drain. Fail on late callbacks, leaked markers or hangs. |
| 2 | Detector quality by workflow | Freeze independently labeled benign and sensitive cases by detector, locale and workflow. Set limits before evaluation. Measure missed matches, false positives, incomplete checks and span accuracy. Record data rights and label review privately. |
| 3 | Safe policy upgrades | Add a local comparison tool that evaluates the same approved examples under two pinned policies. Summarize changed actions, lost required coverage and new holds without text, labels or policy contents. Verify restoring the previous policy restores the baseline. |
| 4 | Structured content | Start with bounded JSON strings and nested form values. Specify escaping, duplicate keys, path selection, depth, field counts and total bytes. Reject malformed or partially checked input. Test that failure never returns a partly transformed document. |
| 5 | Real-device resource budgets | Measure cold start, steady-state memory, peak memory and p50/p95 latency on a lower-memory Android phone and an iPhone. Repeat long documents, streams, pressure and cancellation. Record OS, device, build and policy versions with aggregate timings. |
| 6 | Integration and upgrade checks | Build a fresh consumer per language against matching packages, then exercise a previous-version upgrade, offline launch, minimum supported OS, error handling and teardown. Document compatibility and recovery for each channel. |

Run the quality and device work alongside feature development. Prioritize a new
detector or locale when a documented workflow needs it and representative
positive and negative examples are available. OCR, image analysis and bundled
models expand the privacy and resource requirements and need separate designs.

## Decision points

**Deterministic SDK.** Before a production recommendation, complete the stress,
consumer and device checks for the supported workflows. Review every path
that can save or send text, including background work. Check the final serialized
payload when composing independent fields can create a new match.

**Optional classifier.** Keep opt-in status until independent quality and
calibration checks pass for each supported model, precision and fallback.
Current synthetic checks include false positives on ordinary technical
questions. A failed or unavailable required adapter must continue to hold
the operation. Benchmark examples used for tuning become development data.

**Distribution.** [Hosted qualification](QUALIFICATION.md) remains separate
from local verification. Follow the [release procedure](RELEASING.md) for a
single qualified candidate, protected signing, immutable source tag, matching
Swift binary and verification of all public consumers. Never combine evidence
from different source revisions or CI attempts.
