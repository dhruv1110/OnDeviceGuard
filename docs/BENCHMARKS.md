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
FP16, plus a 128-byte bitset per check. These figures exclude policy JSON,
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
also checks minimum split size, exact text overlap and both labels. Use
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
