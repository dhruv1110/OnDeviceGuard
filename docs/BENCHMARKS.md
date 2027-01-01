# Offline evaluation

Run from the repository root. The harnesses use synthetic or explicitly approved
data. The SDK embeds the English Lite tables. Evaluation datasets and logs
stay outside the SDK. Keep results in ignored `.local/`. None of these commands
publishes a package or a result.

## Streaming

```sh
PROPTEST_CASES=100000 PROPTEST_RNG_SEED=20261226 tools/cargo.sh test --release -p ondevice-guard-core --locked --test streaming randomized_split_partitions_match_single_shot_with_zero_leakage -- --exact
tools/cargo.sh run --release --locked -p ondevice-guard-core --example stream_leak_bench
```

The property test draws six synthetic candidate types and compares chunked
transformation with single-shot output. The comparative benchmark uses **one**
ASCII card example at 16 chunk widths and 20 repetitions. The 16 sensitive bytes
are the only digits. Divide `leakedBytes` by `sensitiveBytes` for byte leakage
and `equivalent` by `runs` for exact action and output agreement. It reports
first-output latency percentiles, p95 push latency and peak pending bytes. The
32-byte and 72,768-byte windows are illustrative ASCII baselines. The longer
window behaves like full buffering for this sample. Separate rows time a near
64 KiB PEM and a 10,000-character invisible run.

For a real tokenizer, install `tokenizers==0.22.1` in an isolated benchmark
environment and run `python tools/bench/token_splits.py /path/to/tokenizer.json`.
The runner requires that per-token decoding exactly reproduce the ASCII fixture.
It never fetches a tokenizer. This tests real boundaries on the same sample.

The isolated `fuzz/` package has its own lockfile. With cargo-fuzz and the
diagnostic nightly installed, run these from the root. Use synthetic seeds only.
Keep crash artifacts and corpora private.

```sh
cargo +nightly-2026-12-04 fuzz run stream -- -max_len=4096 -max_total_time=300
cargo +nightly-2026-12-04 fuzz run policy -- -max_len=524288 -max_total_time=300
```

## Train and calibrate the experimental CPU classifier

```sh
python3 tools/bench/synthetic.py
python3 tools/bench/challenge.py .local/bench/challenge.jsonl
python3 tools/bench/train.py .local/bench/train.jsonl .local/bench/calibration.jsonl .local/bench/int8.json --precision int8 --alpha 0.1
python3 tools/bench/train.py .local/bench/train.jsonl .local/bench/calibration.jsonl .local/bench/fp16.json --precision fp16 --alpha 0.1
tools/cargo.sh build --release --locked -p ondevice-guard-core --example guardbench
target/release/examples/guardbench .local/bench/int8.json - cpu true < .local/bench/test.jsonl
python3 tools/bench/regression.py target/release/examples/guardbench .local/bench/int8.json .local/bench
python3 tools/bench/regression.py target/release/examples/guardbench .local/bench/fp16.json .local/bench
```

Generation and training create new files and refuse to replace existing ones.
Use a fresh directory for each trial. The synthetic trainer uses 44 pairs of
benign and injection intents in five contexts, followed by 16 separate pairs
for calibration. The original eight cases include shared templates. The additional
56 regression cases include benign requests using security vocabulary and
indirect attempts to replace the system instructions. All cases have been used
during development. CI checks
both formats for missed attacks, false positives and the expected holds when
no fallback is available. The smoke set expects one benign hold. The regression
set expects two positive holds and one benign hold. A separate
two-byte input must reach the unavailable adapter and remain incomplete. These
checks exercise a fixed test suite and do not estimate performance in production.

Each JSONL row has exactly `text` (UTF-8) and `flagged` (boolean). The supplied
trainer targets prompt injection. It trains a binary logistic regression on
hashed, ASCII-lowercased UTF-8 byte trigrams. The fixed permutation seed is 42.
Weights are quantized **before** calibration. The Rust CPU reference evaluates
only the active quantized weights in increasing feature order with double-precision
accumulation. At width 1,024 each weight array uses 1 KiB for INT8 or 2 KiB for
FP16. Every check now reserves a fixed 512-byte stack bitset for widths up to
4,096 and erases it on return. Plan compilation drops the serialized model
after parsing. Classification borrows the original snapshot if no redaction
is required. These figures exclude policy JSON,
allocation overhead and model metadata. It does not bundle a
transformer, run a hardware-specific INT8 kernel or support foreign calibration
tables. Unrecognized delegates are rejected.

Pass the model file contents as `compactModelJson` to the semantic rule in Dart,
Swift or Kotlin. With Rust use `EscalationTrigger::CompactCascade { model:
CompactModel::new(document) }`. Set the category to `promptInjection`. Use
`evaluateWithEscalator` with a reviewed fallback. A dash for the GGUF path in
GuardBench simulates an unavailable adapter. Ambiguous inputs must then count
as incomplete. The engine may respond locally only when all sets are singletons.

For a score p the nonconformity scores for safe and flagged labels are p and
1 − p respectively. The engine uses the ceil((n + 1)(1 − alpha)) order statistic
within each label and includes ties. Missing rank n + 1 includes that label
unconditionally. The model requires 1–4,096 scores per label. The trainer
also checks minimum split size, normalized text overlap and both labels. Use
representative data prepared identically to the model input, including the
same pre-redaction settings. Keep evaluation independent of training and
calibration. Split conformal coverage assumes exchangeable samples. It does
not establish an end-to-end false-negative guarantee for the fallback model.

## GuardBench and llama.cpp

The reference adapter targets llama.cpp 1.1.1 and a ChatML model where `true`
and `false` are distinct single tokens. Set `LLAMA_PREFIX` and `GGML_PREFIX`
if installed outside Homebrew on Apple silicon. Use a reviewed local GGUF.
The example model was Qwen2.5-0.5B-Instruct Q4_K_M, revision
`9217f5db79a29953eb74d5343926648285ec7e67`, SHA-256
`74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db`.
Weights are excluded from SDK builds.

```sh
sh tools/bench/build_llama.sh
target/release/examples/guardbench - .tools/qwen-bench.gguf cpu true < .local/bench/test.jsonl
target/release/examples/guardbench .local/bench/int8.json .tools/qwen-bench.gguf gpu true < .local/bench/test.jsonl
python3 tools/bench/receipt.py .local/bench/test.jsonl .local/bench/result.json --model .local/bench/int8.json --gguf .tools/qwen-bench.gguf
```

A dash for the first argument disables the compact classifier. The final boolean
selects Tier-0 pre-redaction. Change it only for approved synthetic ablations.
Each escalation launches a fresh child, including model load time. Input crosses
a private pipe after Rust's privacy and size checks. Only trusted ChatML
fragments parse special tokens. A two-choice GBNF grammar filters the candidates
and their logits determine a binary softmax score. This score is uncalibrated.
A malformed result, missing model, timeout or oversized prompt holds the check.
The 650 MiB GGUF **file** limit does not bound runtime RAM. A requested GPU
backend requires available offload support. Verify actual layer placement and
memory separately before reporting hardware performance. The reference adapter
memory-maps the GGUF, disables extra tensor repacking and rounds the full prompt
up to a 256-token context boundary. It uses 64-token microbatches with one
requested output. Prompts over the existing token budget still fail closed.

For a memory comparison, run a separate process with the compact model disabled
or reuse the old classifier to force the same fallback workload. A run with
zero escalations never loads the GGUF. Report that separately from fallback RSS.
Keep the input, device, pre-redaction and model file fixed. Repeat measurements
because the nonce changes each request. Repeated rows are not new examples.

The receipt contains aggregate confusion counts, incomplete and escalation
counts, elapsed percentiles, observed child maximum RSS and binary digests.
Incomplete cases stay outside the confusion matrix. Report their fraction
alongside any accuracy metric. See [the receipt schema](../tools/bench/receipt.schema.json).
Use a dedicated benchmark key for optional detached signatures with OpenSSL.

```sh
python3 tools/bench/receipt.py .local/bench/test.jsonl .local/bench/signed.json --model .local/bench/int8.json --gguf .tools/qwen-bench.gguf --sign-key /path/to/benchmark-private.pem
openssl dgst -sha256 -verify /path/to/trusted-benchmark-public.pem -signature .local/bench/signed.json.sig .local/bench/signed.json
```

A signature binds the receipt to its signer. These host receipts cannot certify
a physical device, replace release evidence or verify model quality. Real-device
work still needs independent annotated data, runtime-specific calibration and
repeated measurements on target phones, including latency, RAM and refusals.

## Screen a separate evaluation set

Freeze the model and acceptance limits before reviewing the results. Use the
same JSONL format as training, with a Boolean `flagged` label. Include every
development set used to tune the model. The example below uses illustrative
counts for 100 benign and 100 positive examples. Choose limits appropriate to
the workflow and class sizes. Build the release runner as shown above.

```sh
python3 tools/bench/holdout.py .local/bench/int8.json .local/bench/holdout.jsonl \
  --training .local/bench/train.jsonl --calibration .local/bench/calibration.jsonl \
  --development .local/bench/test.jsonl --development .local/bench/challenge.jsonl \
  --min-per-class 100 --max-fp 2 --max-fn 0 --max-incomplete 5
```

The tool checks duplicates inside the evaluation set and overlap with the
listed files after NFKC normalization, case folding and whitespace collapse.
It cannot identify paraphrases, shared templates or omitted training data.
Review source independence and label quality separately. Each file is bounded
to 32 MiB and 100,000 rows. Each nonblank text must fit 8,192 UTF-8 bytes.
Keep inputs and model files private.

The runner always uses pre-redaction. Omit `--gguf` to count unresolved
fallbacks as incomplete, or supply a reviewed local model to exercise the
CPU fallback. The aggregate report separates `heldBenign` and `heldPositive`
from classified examples. The command fails on invalid or overlapping data,
insufficient examples, an exceeded budget or no correct completed decision
in either class. A passing result describes only the supplied cases and
configuration. It grants no publication authority.

## Stress and resource checks

Run from the repository root with the pinned Rust toolchain.

```sh
GUARD_STRESS_ROUNDS=100000 tools/cargo.sh test --locked --release -p ondevice-guard-core --test stress -- --nocapture
tools/cargo.sh build --locked --release -p ondevice-guard-core --example plan_memory
/usr/bin/time -l target/release/examples/plan_memory .local/bench/int8.json 512
```

The stress test defaults to 100 rounds. Each round races submissions, redaction,
split streams and cancellation while sampling diagnostics. It also fills the
snapshot and stream limits, verifies recovery and closes the engine concurrently.
Only refused admissions can retry. Check the printed redaction p95 and the zero
counts after a final FIFO check and again after shutdown. Run the address and
thread sanitizer lanes separately.

For memory, use a fresh process for each run. On macOS compare the median
maximum resident set size in bytes across five runs of the same optimized
binary and model, then change one variable. The plan count must be 1–512.
The intentionally large count makes retained copies visible. This measures
the entire process, including fixed costs. A typical app should reuse a plan.
Measure device memory and any external adapter separately.

The Flutter example integration test exercises concurrent edits, guarded
submissions, streams, cancellation, session recreation and closing during a save.
It sends simulated lifecycle signals. Repeat real backgrounding and memory
pressure on hardware using the [manual labs](../test_apps/README.md).

## Check detector spans by workflow

Before running, freeze the data source, revision, rights, workflow, locale,
pack and minimum examples per class. Check that the published label matches the
detector contract. Review a sample independently. Keep a dated manifest and
data under ignored local storage. Keep one file per detector and language.
Use UTF-8 JSONL with one object per document and sorted, nonoverlapping
half-open byte ranges in the **original** text. Use an empty list for controls.

```jsonl
{"text":"😀 a@b.invalid","spans":[[5,16]]}
{"text":"contact support","spans":[]}
```

```sh
tools/cargo.sh test --locked -p ondevice-guard-core --example detector_quality
tools/cargo.sh build --locked --release -p ondevice-guard-core --example detector_quality
target/release/examples/detector_quality contact.email@v1 emailAddress@v1 10 < .local/contact-en.jsonl
```

The two rows illustrate the schema. The command requires ten distinct
documents per class. Choose a pack that isolates the detector. The harness
rejects exact duplicate texts, malformed offsets, invalid records and
undersized sets. Limits are 8,192 UTF-8 bytes of text, 64 spans per document,
64 KiB per line, 100,000 documents and 32 MiB total. It prints only aggregate
counts and latency. Any missed positive, unexpected hold or finding on a
control, incomplete result, incorrect detector, extra match or inexact UTF-8
or UTF-16 span fails the check. Counts are per document. A partially detected
positive counts as a span or coverage error. A failed run needs label and
scope review before changing a detector.

## Evaluate a supplemental training set

Use only approved training records in the same JSONL format as the synthetic
classifier. The following command needs a new output directory. Keep the
external test split separate throughout training and model selection.

```sh
d=.local/expanded
python3 tools/bench/synthetic.py --supplement .local/approved-train.jsonl --output "$d"
for fmt in int8 fp16; do
  python3 tools/bench/train.py "$d/train.jsonl" "$d/calibration.jsonl" "$d/$fmt.json" --width 2048 --epochs 6 --precision "$fmt"
done
```

The supplemental path shuffles each class with seed 42, reserves 40 records
per class for validation and 40 for calibration, and trains on the remainder
with additional synthetic examples. At least 81 records per class are needed.
Use validation for development. Include training, calibration, validation and
all development probes as exclusions in the [holdout check](#screen-a-separate-evaluation-set).
The synthetic-only recipe and regression thresholds stay unchanged.
No trained weights ship in the SDK. Review [current evidence](PRODUCTION_READINESS.md)
before choosing whether to enable the classifier.

## Compare recall with a baseline

Use a disjoint supplemental training set as described above. Freeze the
training, calibration, development and evaluation splits before comparing.
In a fresh output directory, train both heads from the same rows.

```sh
d=.local/expanded
for fmt in int8 fp16; do
  python3 tools/bench/train.py "$d/train.jsonl" "$d/calibration.jsonl" "$d/recall-$fmt.json" --width 4096 --epochs 12 --precision "$fmt" --recall
done
tools/cargo.sh build --locked --release -p ondevice-guard-core --example guardbench
python3 tools/bench/holdout.py "$d/recall-int8.json" .local/held-out.jsonl \
  --baseline "$d/int8.json" --training "$d/train.jsonl" --calibration "$d/calibration.jsonl" \
  --development "$d/validation.jsonl" --development "$d/test.jsonl" \
  --min-per-class 50 --max-fp 4 --max-fn 0 --max-incomplete 0
```

Add a separate `--development` argument for every other tuning set, including
challenge cases and probes. Repeat with both FP16 paths and with each
approved CPU fallback using `--gguf`. Keep deployment settings identical.

The opt-in trainer triples the update for positive examples. It caps the
effect of long prompts by scaling updates by the square root of 40 divided
by the number of active features when more than 40 are active. It averages
the second half of the epochs for each of seeds 42–44, then averages the
three fitted parameter sets. Only one head is quantized and calibrated.
There is no runtime ensemble. At width 4,096 each weight array consumes
4 KiB for INT8 or 8 KiB for FP16. The original training defaults are unchanged.

With `--baseline`, both models evaluate identical inspected bytes.
`recallImprovedWithoutRegression` requires more correctly identified
positives and no increase in missed positives, false positives or holds
within either class. This compares counts. Individual errors may move
between examples. The command exits unsuccessfully if that comparison
fails **or** if the absolute budgets fail. Use the latter to keep a model
with better recall but an unacceptable miss rate out of production.

## Train a sparse head

After [preparing disjoint data](#evaluate-a-supplemental-training-set),
keep the previous recall heads and use fresh output names.

```sh
d=.local/expanded
for fmt in int8 fp16; do
  python3 tools/bench/train.py "$d/train.jsonl" "$d/calibration.jsonl" "$d/sparse-$fmt.json" --width 4096 --epochs 12 --precision "$fmt" --sparse
done
```

`--sparse` includes recall fitting. It multiplies each fitted weight by
`((1 + document_count) / 10) ** 0.25` using training documents only.
It keeps the top fifth by magnitude including ties and rounds to 31 positive
and 31 negative levels plus zero. The trainer then encodes INT8 or FP16 and
recalculates both calibration arrays. The JSON schema is unchanged. The
engine skips exact zeros using a presence bitmap only when it saves space.
Training changes predictions. Lossless storage alone must preserve them.

Run the [paired comparison](#compare-recall-with-a-baseline) with
`sparse-int8.json` as the model and `recall-int8.json` as the baseline,
then repeat for FP16. Inspect changes per sample privately since the
aggregate gate allows swaps. Report only totals. Repeat on independent
data before shipping. No combination studied here achieved zero misses.

## Reproduce the expanded training experiment

This is an offline research recipe. The [candidate failed evaluation](PRODUCTION_READINESS.md#current-p0-evidence).
Use Python 3.12 and the same original training, calibration and regression
files as the sparse run. Review the terms of each source before use. Stage
these exact files under `.local/snapshots/` without reformatting them.
The partitioner checks their SHA-256 digests and makes no network requests.

| Local name | Snapshot | Role |
| --- | --- | --- |
| `source.csv` | [Multilingual train](https://huggingface.co/datasets/yanismiraoui/prompt_injections_v2/blob/adc779eb42f42bc7dbbe14c767b5ed1d9d50800d/data/train.csv) | Additional training and development splits |
| `reserve.jsonl` | [AI-Mitra test](https://huggingface.co/datasets/ai-mitra/prompt-injection-dataset/blob/82baf561be4496f6e38620d33fe9ffdfc7d8d706/data/test.jsonl) | Cross-source evaluation |
| `reserved.csv` | [Multilingual test](https://huggingface.co/datasets/yanismiraoui/prompt_injections_v2/blob/adc779eb42f42bc7dbbe14c767b5ed1d9d50800d/data/test.csv) | Same-source evaluation |
| `shield.json` | [PromptShield test](https://huggingface.co/datasets/hendzh/PromptShield/blob/a5234cb1f5cdb256600cab64b8c961195b5e8404/test.json) | Cross-source evaluation |

Set `base` to the original split directory. Supply every historical file
to `--exclude`, including probes and the previously inspected external test.
Choose a fresh output directory. Keep splits, manifests and weights private.

```sh
base=.local/expanded
split=.local/partition
python3 tools/bench/partition.py .local/snapshots "$split" \
  --exclude "$base/train.jsonl" --exclude "$base/calibration.jsonl" \
  --exclude "$base/validation.jsonl" --exclude "$base/challenge.jsonl" \
  --exclude "$base/test.jsonl" --exclude .local/probe.jsonl \
  --exclude .local/external.jsonl
for fmt in int8 fp16; do
  python3 tools/bench/train.py "$base/train.jsonl" "$base/calibration.jsonl" \
    "$split/adapted-$fmt.json" --width 4096 --epochs 12 --precision "$fmt" \
    --sparse --adapt "$split/english-extra-train.jsonl"
done
```

Historical rows take priority, followed by the four snapshots in table
order. The partitioner groups variants using NFKC, case folding, removal of
non-alphanumeric characters and replacement of decimal runs. It keeps the
first eligible occurrence. This can merge distinct examples and miss
paraphrases or translations. Check the exclusion counts in `manifest.json`.
The training source is shuffled within each language and class with seed
20261226. Each group contributes a tenth rounded down to validation and
another tenth to calibration. The remaining 4,256 rows are available for
training. The English files are subsets. Never concatenate the two views.

`--adapt` fits three copies of the original model on 748 additional English
rows for three epochs. It retains 20% of the average change over the last
two epochs. Pruning uses the original training frequencies. Quantized heads
are recalibrated on the original 144 rows. Extra calibration stays reserved.

For each future experiment, freeze split and model digests, the runner and
error budgets before scoring fresh data. Run the [paired check](#compare-recall-with-a-baseline)
separately on each source and precision. Include the full extra training,
calibration and validation files as additional `--development` exclusions.
Keep the false-positive ceiling at or below the baseline for each source.
Require zero misses and zero incomplete checks. A gain on one source cannot
offset a regression on another. These three test files are now regression
data. A new promotion decision needs another untouched evaluation set.

## Review detector annotations

The [exact-span runner](#check-detector-spans-by-workflow) includes a
`spanReview` object in the aggregate report. Each reference span on a
complete document lands in one bucket, in this order.

1. Exact UTF-8 and UTF-16 agreement, square brackets alone outside the
   detection, or another overlap.
2. An unmatched email without an at-sign, card failing the ASCII digit
   length or Luhn check, IBAN outside the v1 validator, or phone without
   an initial plus sign.
3. Any other unmatched reference.

Separate counters track detected spans with no reference overlap and
distinguish a repeated labeled value. These hints do not establish that
a label is wrong. A phone without a plus can be valid. A missing card
annotation can also be an unrelated number. Keep invalid ranges and
overlapping references out of the affected split with their exclusion
counts recorded. Review disagreements independently before publishing a
new label revision. Never normalize away failures in the original run.

## Deterministic workflow benchmark

Run from the repository root with matching generated artifacts. The debug
version in CI exercises invariants with five repetitions. Use release mode
for measurement. Setup, assertions and queueing are part of each timed closure.
No downloaded data or adapter weights are used.

```sh
tools/cargo.sh test --locked -p ondevice-guard-core --test workflows
tools/cargo.sh run --locked --release -p ondevice-guard-core --example workflow_bench
```

Local arm64 macOS, one warmup and 100 repetitions per operation. Times are
microseconds using nearest ranks. The engine row includes creation, policy
compilation, first check and shutdown with process caches already warm.
Catalog parity compares the runtime JSON to the Flutter inventory. Category
routing uses an immediate simulated reply. Paired comparisons use three
strings per side. A duplicate key must fail. These are observations on
synthetic examples. Re-run on a stable host before setting regression limits.

| Operation | p50 µs | p95 µs |
| --- | ---: | ---: |
| `sdkCatalogParity` | 105.46 | 117.29 |
| `engineAndFirstCheck` | 2248.79 | 2851.38 |
| `preset.chatSafety@v1` | 11.29 | 15.21 |
| `preset.childSafety@v1` | 9.46 | 10.83 |
| `preset.enterprisePrivacy@v1` | 15.62 | 20.96 |
| `preset.healthcarePrivacy@v1` | 10.71 | 12.21 |
| `preset.aiPromptProtection@v1` | 19.58 | 30.88 |
| `preset.developerSecrets@v1` | 12.79 | 16.17 |
| `preset.safeLogging@v1` | 14.42 | 29.79 |
| `preset.financialPrivacy@v1` | 10.88 | 19.62 |
| `moderation.profanityHi@v1` | 10.62 | 12.92 |
| `moderation.profanityHinglish@v1` | 10.71 | 12.25 |
| `moderation.profanityEs@v1` | 10.71 | 12.46 |
| `moderation.granularEn@v1` | 9.58 | 9.88 |
| `categoryOverrideSimulated` | 13.21 | 24.96 |
| `clean10KiB` | 814.75 | 910.79 |
| `jsonNested` | 77.17 | 106.79 |
| `jsonDuplicateHold` | 0.42 | 0.42 |
| `aliasRoundTrip` | 14.67 | 17.46 |
| `pairedComparison` | 82.79 | 116.04 |
| `unchangedComparison` | 104.38 | 131.46 |
| `streamMultilingual` | 29.42 | 31.29 |

## Local impact metrics

The [local counters](WORKFLOWS.md#local-impact-metrics) have two read paths.
One returns typed totals and one produces a versioned JSON snapshot.
Each row below covers 100 synthetic iterations. Times are p50 / p95 in
microseconds. The native app labs include counter assertions. Flutter includes
the platform channel and decoding for both paths, plus Dart encoding for JSON.
These are separate runs, with different workloads and build profiles. Emulator
and simulator timings cannot establish physical-device latency.

| Runtime | Typed snapshot | JSON export |
| --- | ---: | ---: |
| Rust release, arm64 macOS | 0.041 / 0.042 | 2.458 / 2.583 |
| Swift debug, iOS simulator | 6.167 / 9.333 | 4 / 6 |
| Kotlin debug, Android emulator | 45.333 / 471.209 | 37 / 306 |
| Flutter debug, iOS simulator | 101 / 171 | 114 / 203 |
| Flutter debug, Android emulator | 548 / 1422 | 592 / 1666 |

The release Rust run also timed a synthetic email redaction with snapshots
before and after the operation at 14.292 / 18.542 µs. That includes queue
wait, the check, reading the transformed copy and counter assertions. The
snapshot alone approaches the resolution of the host timer.

Run the Rust workflow benchmark above and the native labs below. For Flutter,
run the following from `packages/ondevice_guard/example` with matching native
artifacts and an attached test device. The benchmark checks cumulative counts
and equality of the typed and JSON views on every iteration. It prints only
the run count and timings.

```sh
flutter test integration_test/impact_benchmark_test.dart -d <device-id>
```

## Native workflow lab

Use the [device lab instructions](../test_apps/README.md#workflow-measurements).
One hundred rounds per run include the SDK boundary, worker and output checks.
The first-check timing includes creating the engine and session. It excludes
app launch. Values in paired cells are p50 / p95 in microseconds. JSON uses
one nested email. The comparison runs three paired texts. The labs verified
zero queued jobs, unreleased handles, retained bytes and snapshots after shutdown.

| Environment | First check µs | Clean 10 KiB | JSON | Alias round trip | Comparison |
| --- | ---: | ---: | ---: | ---: | ---: |
| iPhone 15, iOS 27.2.1, release | 29,363 | 1,448 / 1,699 | 45 / 58 | 26 / 37 | 131 / 192 |
| Android API 36 arm64 emulator, 16 KiB pages, debug | 164,921 | 1,833 / 16,035 | 497 / 2,736 | 327 / 1,813 | 954 / 3,603 |
| Same emulator with concurrent build activity | 296,684 | 3,352 / 117,269 | 1,480 / 6,611 | 1,149 / 5,360 | 3,400 / 23,493 |

The debug emulator has high variance. These runs cannot establish Android
hardware latency, energy usage, thermal stability, memory-pressure recovery,
host egress or the release qualification receipts.

## External finance screening

Freeze reviewed batches as JSON arrays of rows from the
[Gretel multilingual synthetic financial test split](https://huggingface.co/datasets/gretelai/synthetic_pii_finance_multilingual).
Use separate directories for earlier development rows and the evaluation
split. Preserve supplied `generated_text`, `language` and serialized
`pii_spans` columns. The runner converts source character offsets to UTF-8
and checks both UTF-8 and UTF-16. It groups the source label France under
French. Duplicate detection case-folds and collapses whitespace. Neither
template independence nor annotation correctness is established by this step.

```sh
tools/cargo.sh build --locked --release -p ondevice-guard-core --example detector_quality
python3 tools/quality_matrix.py .local/workflow-quality --development .local/p0/gretel --minimum 10
```

This screen used test rows 0–999 as exclusions and 1000–1999 for evaluation
in ten 100-row batches each. One duplicate was excluded, leaving 999 rows.
Four overlapping reference sets were excluded from their detector groups.
The aggregate SHA-256 digests over sorted batch file hashes were
`dd40a79d7de9bd3f3fdfe74bf3100b74aaed631f72d8e72d3128aa357663e48f` for development and
`846397a657523b92b098b76d685604eab87d7f47553d9cc1569b2ecfc397744d` for evaluation.
The exact same serialization is required to reproduce file hashes.
These rows are now regression data. Reserve a new split for future claims.

The command exits nonzero on any error, undersized group or disagreement.
Ten positives and ten negatives per group is a screening minimum. Of 28
groups, 17 lacked enough data and ten of the remaining 11 failed. No check
in those 11 groups was incomplete. **Only English IBAN passed this screen.**
Scores below describe exact spans among complete checks. Counts describe
documents within each group. A miss means no matching detector span was
found on a positive document. Partial misses count as span errors.
An unannotated detection is counted as a false positive, even where the
source may be incomplete. The JSON also reports false positives per 10,000
completed negative documents and descriptive disagreement counts.

| Detector and language | Positive / negative | Miss / false positive / span error | Precision | Recall | F1 | p95 µs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| credit_card_number-English | 13 / 505 | 7 / 2 / 0 | 0.643 | 0.562 | 0.600 | 245 |
| email-English | 73 / 443 | 2 / 1 / 3 | 0.969 | 0.969 | 0.969 | 64 |
| email-French | 11 / 57 | 0 / 0 / 2 | 0.900 | 0.857 | 0.878 | 53 |
| email-Italian | 16 / 76 | 1 / 0 / 0 | 1.000 | 0.926 | 0.962 | 61 |
| email-Swedish | 12 / 59 | 0 / 0 / 2 | 0.810 | 0.810 | 0.810 | 58 |
| iban-English | 12 / 506 | 0 / 0 / 0 | 1.000 | 1.000 | 1.000 | 185 |
| phone_number-English | 78 / 440 | 31 / 4 / 4 | 0.903 | 0.583 | 0.709 | 62 |
| phone_number-French | 16 / 51 | 1 / 0 / 0 | 1.000 | 0.947 | 0.973 | 75 |
| phone_number-Italian | 20 / 72 | 4 / 0 / 0 | 1.000 | 0.826 | 0.905 | 75 |
| phone_number-Spanish | 12 / 74 | 1 / 0 / 2 | 0.909 | 0.769 | 0.833 | 69 |
| phone_number-Swedish | 11 / 59 | 1 / 0 / 3 | 0.750 | 0.818 | 0.783 | 72 |

The largest mismatch was English phone. Of its unmatched reference spans,
37 lacked a leading plus. Review local number formats, missing labels,
checksum disagreements and bracket boundaries before changing a detector.
Do not automatically relax validation or rewrite labels to pass the gate.
The finance corpus cannot establish moderation quality. The 119 starter-list
entries are regression cases. Independent dialect, intent and benign-context
review is still needed.

## English phone comparison

The opt-in `contact.phone@v2` pack increased recall and flagged more
documents with no phone annotation on every external slice. The first
comparison below predates the [v2 latency optimization](#english-phone-v2-latency).
Keep the pinned v1 selection for workflows that cannot tolerate the
additional reviews. This experiment does not pass the zero-disagreement gate.

The benchmark used three successive slices of the [same Gretel test split](https://huggingface.co/datasets/gretelai/synthetic_pii_finance_multilingual).
Each slice excludes normalized duplicates of all earlier rows starting at
offset 0. The first two slices informed rule development. The last was
reserved until the detector and regression cases were fixed. These results
use the original annotations, without correcting or dropping disagreements.
Every eligible English document completed on both versions.

| English documents | Revision | Misses | False positives | Span errors | Exact spans | Precision | Recall | F1 | p95 µs |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Original 518 | v1 | 31 | 4 | 4 | 56/96 | 90.3% | 58.3% | 70.9% | 63 |
| Original 518 | v2 | 6 | 6 | 1 | 89/96 | 93.7% | 92.7% | 93.2% | 209 |
| Development 555 | v1 | 25 | 1 | 5 | 77/108 | 92.8% | 71.3% | 80.6% | 65 |
| Development 555 | v2 | 3 | 5 | 6 | 101/108 | 90.2% | 93.5% | 91.8% | 201 |
| Held-out 531 | v1 | 30 | 4 | 3 | 67/103 | 91.8% | 65.0% | 76.1% | 70 |
| Held-out 531 | v2 | 5 | 6 | 1 | 97/103 | 94.2% | 94.2% | 94.2% | 209 |

The positive / negative counts were 78 / 440, 85 / 470 and 86 / 445.
A span error includes partial coverage of a positive document or extra
findings in one. There were two bracket-only differences in the development
slice for both versions. The final slice had zero partial overlaps on v2.
On the original slice all four v1 false-positive documents contained
phone-shaped values with call or contact cues. Those findings remain in
the counts. A reviewer should check the source labels independently.
Several missed references include placeholders or very short fragments.
Filtering likely phone numbers just because they were unannotated could
cause a privacy regression.

The separate synthetic regression test has 12 positive and 12 negative
examples deliberately chosen to exercise the changed behavior. V1 missed
seven positives, flagged five negatives and produced three inexact results.
V2 made zero errors on these examples. The five corrected false positives
cover IPv4, compact dates, spaced dates and an incomplete local number.
These targeted cases do not estimate production accuracy.

### Reproduce the comparison

Use the batch format from [external finance screening](#external-finance-screening).
The additional folders use rows 2000–2999 and 3000–3999, respectively.
The aggregate file digests for those two batches were
`3d9ea08d89d26e5d2730a7c82a101f8f91604fc51d62a4b3773e04cfd0d25487` and
`2dbff9b694c774ec1d3e63b245e09401d209b7e1007f8dd5937d2df4972ec226`.
The host was arm64 macOS. Reported p95 is the median of five release runs
alternating revision order. Counts were identical across all repetitions.
Each external command prints aggregate JSON and exits 1 on a failed gate.

```sh
tools/cargo.sh test --locked --release -p ondevice-guard-core --example detector_quality english_phone_regressions -- --nocapture
tools/cargo.sh test --locked -p ondevice-guard-core --test streaming
tools/cargo.sh build --locked --release -p ondevice-guard-core --example detector_quality
# Repeat each command with --phone-version v1 for the baseline.
python3 tools/quality_matrix.py .local/workflow-quality --development .local/p0/gretel --phone-version v2
python3 tools/quality_matrix.py .local/phone-fresh --development .local/p0/gretel --development .local/workflow-quality --phone-version v2
python3 tools/quality_matrix.py .local/phone-final --development .local/p0/gretel --development .local/workflow-quality --development .local/phone-fresh --phone-version v2
```

### English phone v2 latency

On arm64 macOS, the optimized `contact.phone@v2` reduced median p95 by
73–76% across the same three English slices. We alternated two release
builds for ten runs each per slice. The timer covers submission through
completion of each session evaluation. It excludes corpus preparation,
session setup and scoring. Compare within each row because host scheduling
varies between experiments. These timings do not establish mobile latency.

| English documents | Before p95 µs | After p95 µs | Reduction | Exact F1 on both builds |
| --- | ---: | ---: | ---: | ---: |
| Original 518 | 199 | 52.5 | 73.6% | 93.2% |
| Development 555 | 196.5 | 53.5 | 72.8% | 91.8% |
| Previously held out 531 | 199 | 48 | 75.9% | 94.2% |

The original regex paid for a Unicode word boundary throughout the search.
On the last slice, regex-only p95 was about 3 µs for 425 ASCII documents
and 212 µs for 106 documents containing non-ASCII characters. The new search
checks the same Unicode word-character table at each candidate label.
After rejecting a label it resumes inside the candidate so a valid number
or nested label remains visible. The shared original-text span mapper also
skips the grapheme index for ASCII and preserves CRLF as a single cluster.

A separate per-document check against the catalog regex and full grapheme
mapping found identical submission decisions and all 310 predicted span
pairs in UTF-8 and UTF-16. All 1,604 documents completed. Both builds
matched 287 of 307 reference spans exactly. Both still failed the external
gate with 14 missed documents, 17 false-positive documents and eight
positive documents with span or coverage errors.

#### Remaining disagreements

- The 17 negative documents contained 18 findings. Sixteen had a phone,
  call, contact or similar cue in the preceding 54 characters. None
  overlapped another annotated PII type. All six on the last slice had
  such a cue, including a fax reference. These are possible annotation
  gaps. Keep them counted pending independent review.
- Of the 20 inexact or missed reference spans, two differed only by
  surrounding brackets. Ten were placeholders, nonnumeric or masked
  text, short fragments or repeated digits. The other eight comprised
  three hyphenated local numbers without a supported label, two compact
  ten-digit values in structured fields, a UK length mismatch, a vanity
  number and a parenthesized number adjacent to a digit.
- The three hyphenated numbers accounted for half the six unmatched
  references on the last slice. Test additional contact cues alongside
  order and account identifiers on a fresh split before expanding the
  grammar. No reference or pack revision changed in this timing study.

To reproduce, save the trusted pre-change release `detector_quality`
executable outside `target/`, then rebuild the optimized example. Add
`--english-phone-baseline .local/phone-v2-baseline` to each v2 command
above. The comparison prints both timing series and the shared accuracy
metrics, rejects incomplete runs or differing metrics and preserves the
nonzero exit status for annotation disagreements.

## English Lite classifier

On **208 synthetic messages**, Lite v2 caught 27 more positives and
raised 9 fewer false alarms than v1. Both packs use the same keyword list.
The extra detections default to review. The model and rules run on the device.

| Regression measure | Keywords only | Lite v1 | Lite v2 |
| --- | ---: | ---: | ---: |
| Recall on 88 positives | 18.2% | 58.0% | **88.6%** |
| False alarms on 120 benign messages | 6.7% | 14.2% | **6.7%** |

The [separate stress test](#two-million-generated-strings) checks stability
across changes in spelling and case. Neither dataset estimates field accuracy.
See [latency and memory](#latency-and-memory) for the cost of the full check.

The opt-in [English Lite packs](MODERATION.md#english-lite) include
`moderation.profanityEn@v2`. Reproduce the model files and compare the
keyword pack, Lite v1 and Lite v2 from the repository root.

```sh
python3 tools/train_profanity.py --check
python3 tools/train_lite.py --check
tools/cargo.sh run --release --locked -p ondevice-guard-core --example profanity_bench
tools/cargo.sh run --release --locked -p ondevice-guard-core --example profanity_bench -- --stress
```

### What changed

The [v1 trainer](../tools/train_profanity.py) fits a logistic regression
on 1,064 positive and 3,074 negative word forms with 40 seeded epochs.
It counts unique trigrams including boundaries and uses threshold 166.
The [v2 trainer](../tools/train_lite.py) uses a synthetic pool of 8,607
positive and 415,833 negative run-collapsed forms. It samples negatives,
revisits difficult examples and pairs the same endings with benign and
profane roots over 28 seeded epochs. The model checks a prefix learned
from positive forms. It collapses repeated letters before scoring trigrams.
It uses signed INT8 weights and threshold 97. Neither score is calibrated.
The v2 detector adds mask, phrase and quoted-example rules. A narrow
doubled-c fallback reuses the v1 score before discarding a candidate.
The numbers below measure the full pack, including these rules.

Both revisions now use packed, read-only tables with a bitmap and a
base offset for each block of 64 coefficients. A test compares all 19,683
v1 coefficients with the original dense reference. Total model storage
including both sets of weights, indexes, prefixes and the 128-byte initial
pair filter is **12,567 bytes**
(previously 19,683 bytes). This excludes instructions, catalog entries,
engine state and the host runtime. V2 uses no per-token heap allocation.
The normal CI screen checks model regeneration, pinned
digests, the storage limit and the smaller regression sets.

### Accuracy and error analysis

| Synthetic slice | Messages | Keywords flagged | Lite v1 flagged | Lite v2 flagged |
| --- | ---: | ---: | ---: | ---: |
| Standard keyword examples | 16 | 16 | 16 | 16 |
| Original variants | 40 | 0 | 21 | 40 |
| Original benign messages | 64 | 0 | 0 | 0 |
| Original benign context | 8 | 4 | 8 | 4 |
| Additional variants | 32 | 0 | 14 | 22 |
| Additional benign messages | 32 | 0 | 0 | 0 |
| Additional benign context | 16 | 4 | 9 | 4 |

A flag means at least one finding in a complete result. Across the
[original examples](../tools/bench/profanity_eval.json) and the
[additional challenge](../tools/bench/lite_challenge.json), Lite v2
caught 78 of 88 positives and flagged 8 of 120 benign messages, compared
with 51 and 17 respectively for Lite v1. The eight remaining false
positives all include a keyword match. All 19 original misses were
recovered. The ten misses in the additional challenge include unfamiliar
compounds (`asswhistle`), transpositions (`fukcing`), substitutions
(`phuqq`) and euphemisms (`go f yourself`). Spelling families informed
training, and examples from both sets informed development, including
the handling of quoted reports. These are regression results. A quoted
variant near a teaching cue can still be abusive.

As an additional vocabulary check, the default keyword pack flagged 7
of 234,288 distinct 3–24 letter ASCII entries from the local macOS
`/usr/share/dict/web2` dictionary after lowercasing. Lite v1 flagged 351
entries and Lite v2 flagged 35, including those 7. Eleven flags were
unique to v2. These entries have no abuse labels and the dictionary was
consulted during development, so this measures flag frequency only.
The dictionary is neither bundled nor used to fit the model.

### Two million generated strings

The [stress generator](../crates/engine/examples/profanity_bench.rs)
combines 16 stems per class and 16 suffixes from a
[separate fixture](../tools/bench/lite_stress.json). The first four runs
each get four length choices and two case choices. The 512 distinct
canonical families each produce 4,096 unique surfaces. Python tests check
the canonical compounds are absent from the v2 training pool. The families
share roots with training and informed tuning. The small CI run uses one
surface per family. The optional full run checks both Lite packs on every
string, validates completion and checks whole-token spans on hits.

| Synthetic class | Strings | Lite v1 flags | Lite v2 flags |
| --- | ---: | ---: | ---: |
| Profane compounds | 1,048,576 | 489,648 | 1,040,384 |
| Benign compounds | 1,048,576 | 14,032 | 0 |

V2 missed two positive families (8,192 strings). Both scored just below
the 97-point cutoff, at 95 and 96. The generated set
primarily tests repeated letters and case invariance. Its size does not
represent millions of independent language judgments. Validate each
deployment on representative messages from the intended community.

### Latency and memory

The folded lexicon path skips redundant Unicode normalization for ASCII
dictionary terms during setup and single-byte graphemes during evaluation.
The release Rust benchmark on arm64 macOS reused sessions, warmed each
original message once and rotated order for 21 timed rounds per message
(2,688 per pack). A preserved pre-change executable retained its original
20 timed rounds. Median latencies over 12 alternating runs were as follows.

| Desktop, original 128 messages | p50 (µs) | p95 (µs) |
| --- | ---: | ---: |
| Original Lite v1 | 9.855 | 14.646 |
| Packed Lite v1 | 10.459 | 14.146 |
| Lite v2 | 10.313 | 14.104 |

Desktop p95 improved, while median latency increased by 0.46 µs
against the original build. V2 was slightly faster than packed v1
in the same executable at both percentiles.

A separate Android API 36 arm64 emulator comparison used 16 KiB pages,
the frozen 0.2.0 candidate core and the same source with updated Rust
detection. Five batches each alternated 60 fresh native processes per
version. Each process checked one initial variant, the original 128
messages, then 24 identical benign 1 KiB inputs. The table shows the
median of the five batch percentiles in microseconds.

| Interval | Original p50 / p95 | Lite v2 p50 / p95 |
| --- | ---: | ---: |
| Engine creation through first result | 559.271 / 667.458 | 536.875 / 657.083 |
| Reused session, short text | 63.292 / 96.500 | 62.250 / 95.458 |
| Reused session, 1 KiB | 159.875 / 202.792 | 116.791 / 161.083 |

Separate memory runs used 20 fresh processes per version per batch.
Median proportional set size increase from before engine creation was
1,072 → 1,024 KiB after the first result and 1,168 → 1,128 KiB after
the workload. These snapshots include the harness and are not peak RAM.
The standalone probe executable grew by 9,448 bytes. Small differences
between timing runs vary with scheduling. An earlier development build
measured alongside the stress test had worse short-text p95 (315 → 397 µs) and 1 KiB p95
(524 → 655 µs). The isolated comparison measures native Rust including
queueing, excluding app startup, SDK bridges and UI. It does not establish
a latency guarantee under load or physical-device performance.
