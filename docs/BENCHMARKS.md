# Offline evaluation

Run from the repository root. The harnesses use synthetic or explicitly approved
data and keep model weights, dataset rows and logs outside the SDK. Keep results
in ignored `.local/`. None of these commands publishes a package or a result.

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
