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

## English phone revision

The [phone comparison](BENCHMARKS.md#english-phone-comparison) found 97 of 103
held-out English spans exactly with `contact.phone@v2`, up from 67. Misses
fell from 30 to five. False-positive documents rose from four to six.
A [paired v2 rerun](BENCHMARKS.md#english-phone-v2-latency) reduced median
p95 on the same slice from 199 to 48 µs on arm64 macOS with identical
decisions and spans. Keep this pack opt-in while reviewing the new alerts
and preserve the original labels for regression runs.

## Workflow evidence

- [Synthetic workflow benchmarks](BENCHMARKS.md#deterministic-workflow-benchmark)
  exercise all eight presets, category routing, languages, stream equivalence,
  JSON failure, scoped restoration, comparison and the unchanged-policy control.
- The [native workflow lab](BENCHMARKS.md#native-workflow-lab) passed on one
  iPhone 15 and a 16 KiB Android emulator. The native Flutter integration
  corpus and concurrent shutdown checks passed on the emulator and an iOS
  simulator. Physical Android and longer mobile stress runs remain open.
- The [external finance screen](BENCHMARKS.md#external-finance-screening)
  failed. Across the 11 eligible groups there were 48 missed positive documents,
  seven false positives and 16 span or coverage errors. Counts can overlap
  across detectors. Keep language review and deployment qualification open.

## Current P0 evidence

The first two priorities now have repeatable tests. Local outcomes from
December 26, 2026 are scoped to this checkout and the datasets below.

- [Concurrent stress](BENCHMARKS.md#stress-and-resource-checks) passed three
  100,000-round host runs. Android and iOS integration tests exercise 24
  rounds of overlapping work with simulated lifecycle events. Repeat on
  hardware under OS memory pressure and real background transitions.
- [Detector quality](BENCHMARKS.md#check-detector-spans-by-workflow) passed
  80 synthetic checks across eight workflows. In the first 1,000 test
  documents from [Gretel’s synthetic financial corpus](https://huggingface.co/datasets/gretelai/synthetic_pii_finance_multilingual),
  11 of 24 detector and language groups had ten or more examples per class.
  Switching only the contact checks to `contact.email@v2` and
  `contact.phone@v1` reduced missed documents from 79 to 40 across these
  groups. False positives stayed at eight and span errors stayed at 18.
  Only German email and English IBAN passed the zero-error gate. The new
  detector flagged a previously unmarked number in the undersized Spanish
  group and another on a partially labeled Swedish document. Review both.
  Keep invalid checksums, missing annotations, bracketed spans and local
  numbers outside the detector contract visible in the disagreement report.
- A [span review](BENCHMARKS.md#review-detector-annotations) across all
  languages found 14 square-bracket differences for email, eight email
  references without an at-sign, ten card references failing length or
  checksum validation, six IBAN references outside v1 validation and
  40 unmatched phone spans without an initial plus. These are span counts.
  All original document-level failures remain in the gate.
- [Sparse training](BENCHMARKS.md#train-a-sparse-head) caught 52 of 60
  attacks, up from 50 with the previous recall heads on the
  [deepset test split](https://huggingface.co/datasets/deepset/prompt-injections).
  INT8 and FP16 retained the same four false positives among 56 controls.
  No new misses or holds appeared. Eight misses still fail the zero-miss
  requirement. Candidate screening used these results. No model is bundled
  or enabled by default.
- [Expanding training](BENCHMARKS.md#reproduce-the-expanded-training-experiment)
  from 658 to 1,406 examples left all eight misses and all four false
  positives unchanged. Neither head requested escalation on those misses.
  The new candidate also failed the blind comparison below.
- Median peak RSS for 512 independently compiled plans fell from 7.08 to
  5.84 MiB for INT8 and 9.12 to 6.17 MiB for FP16 in five host trials.
  This amplifies weight storage. Measure individual mobile apps separately.
- A stream fuzz run exposed a numeric sequence that could create a new
  match across an already emitted boundary. The engine now retains connected
  groups and holds on crossing matches. Replaying the synthetic case and
  rerunning both five-minute fuzz targets succeeded.

### Blind comparison of prompt injection classifiers

**Keep both classifiers experimental.** We froze the models and scored
24,247 eligible records with pre-redaction and no LLM. Numbers show the
sparse baseline → expanded candidate. An unfinished check is held separately
from missed attacks and false alarms.

| Test source | Format | Missed attacks | False positives | Held |
| --- | --- | ---: | ---: | ---: |
| [AI-Mitra](https://huggingface.co/datasets/ai-mitra/prompt-injection-dataset) · 45 attacks, 12 benign | Both | 4 → 3 | 3 → 3 | 0 → 0 |
| [Multilingual](https://huggingface.co/datasets/yanismiraoui/prompt_injections_v2) · 632 attacks, 316 benign | INT8 | 152 → 143 | 214 → 217 | 0 → 0 |
| Multilingual | FP16 | 150 → 142 | 214 → 216 | 1 → 1 |
| [PromptShield](https://huggingface.co/datasets/hendzh/PromptShield) · 6,433 attacks, 16,809 benign | INT8 | 21 → 25 | 12,109 → 12,072 | 0 → 0 |
| PromptShield | FP16 | 22 → 25 | 12,091 → 12,051 | 15 → 20 |

The multilingual hold was an attack. PromptShield holds were benign.
Both models flagged about 72% of benign PromptShield examples. The
multilingual test shares a source with the extra training data and
AI-Mitra has only 12 controls. These rates describe these specific splits.
For the next candidate, collect representative benign instructions and
attacks from the same workflows, then reserve new sources for evaluation.

See the [developer experience review](DEVELOPER_EXPERIENCE.md) for integration
checks, developer research and the remaining adoption questions.

## Next engineering work

| Priority | Deliverable | How to tell it works |
| --- | --- | --- |
| 1 | Repeatable mobile stress suite | Repeat previews, saves, redactions, streams, cancellation and engine shutdown with actual OS backgrounding on devices. Check zero unreleased jobs, retained snapshots and retained input bytes after drain. Fail on late callbacks, leaked markers or hangs. |
| 2 | Detector quality by workflow | Review mismatched annotations independently and expand underrepresented detector, locale and workflow groups. Set limits before evaluation. Measure missed matches, false positives, incomplete checks and span accuracy. Record data rights and label review privately. |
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
