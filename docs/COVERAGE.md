# Detector coverage and result handling

Start with the five default checks below. For email, international phone
numbers, regional IDs and additional credentials, see [opt-in packs](#opt-in-pack-contract).
These checks identify possible matches. They cannot confirm issuance, account
existence, credential validity or whether a key can be decoded.

[Normalization and offsets](#normalization-and-offsets) ·
[Decisions and artifacts](#decisions-and-artifacts) ·
[Resource defaults](#resource-defaults) ·
[Streaming holdback modes](#streaming-holdback-modes) ·
[Local LLM semantic escalation](#local-llm-semantic-escalation)

## Built-in rules

The five default rules are required. The last entry describes how to add your own.

- `paymentCard`: 13–19 ASCII digits in the identifier view, optionally separated by one space or hyphen, word boundaries, Luhn checksum, excludes all-zero candidates. No issuer/BIN database. Ordinary numbers can pass Luhn; some real identifiers will be missed.
- `iban`: declared lengths and mod-97 checksum for AT, BE, CH, DE, DK, ES, FI, FR, GB, IE, IT, LU, NL, NO, PL, PT, SE. This is an explicit subset. It does not validate all country-specific BBAN syntax or bank/account allocation. Spaces are supported; arbitrary punctuation is not. Capabilities expose these countries.
- `usSsn`: formatted `AAA-GG-SSSS`, or nine digits immediately following `SSN` / `SOCIAL SECURITY [NUMBER]` and optional punctuation. Rejects 000, 666 and 900–999 areas, 00 groups and 0000 serials. Bare nine-digit numbers without context are omitted. This is a structural heuristic, never an issuance check.
- `githubPat`: original, case-sensitive text with `ghp_` + 36 alphanumeric characters or `github_pat_` + 22 alphanumeric characters + `_` + 59 alphanumeric characters. No network validation, no checksum validation and no universal token coverage. OAuth/app tokens and other providers are not covered.
- `privateKey`: PKCS8-style, RSA, EC, OpenSSH and encrypted private-key PEM headers with a matching footer and a base64-shaped body. A missing footer, invalid body shape or body beyond 64 KiB makes that rule unavailable and default coverage incomplete. Header/body shape is not cryptographic validation. Certificates and public keys are outside this rule.
### App-defined rules

`customRegex` uses Rust `regex` syntax on original text. Backreferences and lookaround are unsupported. Patterns matching the empty string are rejected; zero-length matches encountered on nonempty text produce no finding. Rule authors must validate intent on representative data.

These are original implementation rules, not a copied commercial rule set. Primary specifications informing validation: [SWIFT IBAN standard and registry](https://www.swift.com/standards/data-standards/iban-international-bank-account-number), [SSA SSN randomization](https://www.ssa.gov/employer/randomization.html), [GitHub token format discussion](https://github.blog/engineering/platform-security/behind-githubs-new-authentication-token-formats/), and [Rust regex syntax/complexity](https://docs.rs/regex/latest/regex/). Current implementation code and the locked corpus determine the tested subset; these references do not certify its accuracy.

Email addresses, names, postal addresses, phone numbers, arbitrary passwords, medical facts and semantic context are **not** detected by the default policy. A clean result on those inputs is expected. Do not label the baseline a general PII scrubber.

## Normalization and offsets

The identifier view performs per-extended-grapheme NFKC, ASCII uppercase and removal of U+200B–200F, U+202A–202E, U+2066–2069 and U+FEFF. It does not solve arbitrary homoglyphs or obfuscation. Credentials and custom regex scan original text. Every returned half-open span refers to the original input; normalized findings expand to original graphemes. Original-text findings also expand to grapheme boundaries. UTF-8 and UTF-16 ranges are both supplied. Malformed UTF-8 and unpaired UTF-16 are rejected before scanning.

Allowlist terms are exact, case-sensitive matches against the rule's detector view, including separators. For identifier rules, provide the already normalized representation. Allowlists affect one rule only. Rules may still match overlapping spans, and another rule can block a value allowlisted by the first.

## Decisions and artifacts

| Result | Managed submit | Low-level artifact |
| --- | --- | --- |
| Complete allow, all checks finished, no warnings or findings | Passes the checked original to the callback | None |
| Complete redact | Holds for correction | Redacted copy is readable until release or shutdown |
| Warn, block or needs review | Holds | None |
| Incomplete, canceled, failed or exception | Holds | None |

Precedence: `block > needsReview > redact > warn > allow`. The default policy marks all five built-ins required, redacts matches and uses `needsReview` on unavailability. Required `recordWarning` fallback is rejected. Unsupported JSON enum values/capabilities cannot silently become a weaker detector.

`complete` means every required rule completed. An early block may leave later required coverage skipped, yielding `incomplete/block`. Coverage includes each rule, state and content-free reason. Finding/normalization/deadline limits hold the artifact. Optional rules can record warnings according to explicit policy. No `allow`, `warn` or `redact` decision is returned for incomplete required coverage.

A releasable transformed artifact exists only for `complete/redact`. Overlapping redaction ranges merge and use a deterministic detector placeholder; untouched original text is preserved. `allow`/`warn` do not return a transformed copy. Integrators must bind their own handling of unmodified text to the captured immutable input and result IDs, and must separately decide whether warnings are acceptable. This SDK does not intercept host networking or storage.

Snapshots copy input and use random content-independent IDs. Cross-engine snapshots and released handles are rejected. Results are terminal and shared; repeated completion reads return the same metadata. `cancel()` acknowledges whether it won the terminal-result race; it can report `alreadyTerminal`. Dropping a language task is not a cancellation guarantee. Explicitly call `cancel()` and await the result. A canceled result never exposes an artifact. Release invalidates the handle; engine shutdown cancels work, revokes artifact reads, clears retained artifacts and awaits the worker. Existing host-owned string copies remain outside the SDK's control.

## Resource defaults

| Budget | Default |
| --- | --- |
| Input / normalized view | 256 KiB UTF-8 / 1 MiB |
| Findings | 4,096 per evaluation |
| Retained originals | 8 snapshots, 1 MiB combined |
| Engine work | 1 active job, 4 queued |
| Cooperative deadline | 1 second including queue time |


Apple packages include a privacy manifest declaring system timing reason `35F9.1` for deadline and elapsed-duration measurement. This is a conservative declaration for the native timing dependency; the final linked app and every dependency must still be audited. It does not declare tracking or collected data. See [Apple's required reason API categories and reasons](https://developer.apple.com/documentation/bundleresources/app-privacy-configuration/nsprivacyaccessedapitypes/nsprivacyaccessedapitype).

Result `elapsedMicros` measures worker execution, excluding queue wait. Scan interruption is cooperative between normalization clusters and detector operations; this is not a hard real-time bound or thread preemption.

Limits have validated upper bounds. At most 64 unreleased jobs are retained per engine. Policies permit 64 rules, 4 KiB/pattern, 64 KiB total patterns, at most 64 allowlist entries/rule and 256 KiB total allowlist strings. Regex compiled-size/cache limits are shared across custom rules. Caller-retained policies and language/FFI copies consume additional memory beyond original-input accounting. Flutter adapters additionally cap four engines, 64 policies and 64 jobs per engine.

Zeroization is best effort for library-owned originals, normalized text and artifact buffers. Allocator reallocation, temporary detector candidates, FFI/channel copies, runtime strings, operating-system snapshots and caller copies may persist; secure erasure is not claimed.

`fixtures/contract-v1.json` is a locked synthetic regression corpus. Passing it establishes specified behavior on those cases, not real-world precision, recall, security assurance or legal compliance.

## Opt-in pack contract

The [pack guide](PACKS.md) and [versioned inventory](agents/capabilities.json) describe the new local selection API. Existing v1 capabilities and defaults stay fixed. The extensions below are candidate heuristics. No assigned identity, account, phone line or usable credential is verified. Evaluate false positives and misses with synthetic or appropriately governed examples for each workflow.

| Selection | Scope and limits |
| --- | --- |
| India | PAN structure with holder-type lettering and four digits. Aadhaar requires 12 digits starting 2–9 and the Verhoeff check, optionally spaced or hyphenated in fours. |
| United Kingdom | NINO candidates with allowed prefix letters, six digits and suffix A–D. Spaces between pairs are optional. |
| Canada | SIN candidates in 3-3-3 groups or labeled nine digits, nonzero first digit and Luhn. |
| United States | The original SSN detector plus a separate ABA or routing label check with nine digits, selected prefixes and weighted checksum. No bare routing-number search. |
| International banking | Original 17 IBAN countries plus AD AE AL AZ BA BG BH BR BY CR CY CZ DO EE EG FO GE GI GL GR GT HR HU IL IQ IS JO KW KZ LB LC LI LT LV MC MD ME MK MR MT MU PK PS QA RO RS SA SC SI SK SM ST SV TL TN TR UA VA VG XK. Length and mod-97 only. |
| Contacts v1 | ASCII email, dotted domain, no quoted local part. Phones require a leading plus sign, 7–15 digits, balanced parentheses and a supported calling code. Length heuristics can reject valid numbers. No national-format guessing. |
| Service credentials | Selected prefixed keys and identifiers, assigned cloud keys, supported database URI passwords, Basic and Bearer headers, JWT shapes, webhooks and the legacy PEM and PAT rules. AWS access key IDs and Twilio key IDs alone do not prove secret exposure. Keys without recognized structure or context can pass. |
| Labeled secrets | Separate opt-in. Selected single-line assignment labels with colon or equals, quoted or unquoted values. Skips selected placeholders. Unterminated quoted values and oversized candidates hold required coverage. This is a heuristic, with no general parser for source code, shell or nested documents. |
| Moderation & sensitive lexicons | Separate opt-in packs (`moderation.promptInjection@v1`, `moderation.profanityEn@v1`, `moderation.all@v1`) plus caller-defined multilingual `termList@v1` rules (up to 2,048 terms/rule, 256 B/term, 256 KiB total per policy). Uses a dedicated lexicon view (NFKC, invisible-char strip, Unicode lowercase, and optional curated Cyrillic/Greek homoglyph, combining-diacritic, inline `*`, and leetspeak folding) with whole-word Unicode boundaries by default and full streaming holdback support. Purely numeric/symbol tokens never trigger folded word matches. |

Supported calling codes in this revision are 1, 7, 20, 27, 30, 31, 32, 33, 34, 36, 39, 40, 41, 43, 44, 45, 46, 47, 48, 49, 51, 52, 54, 55, 56, 60, 61, 62, 63, 64, 65, 66, 81, 82, 84, 86, 90, 91, 92, 351, 353, 358, 380, 420, 852, 853, 880, 886, 966, 971, 972, 973 and 974. Local numbers, extension text, obfuscated digits and other regions may be missed.

**New opt-in contact rules.** `emailAddress@v2` adds Markdown-escaped
underscores in the local part and Unicode letters in domain labels. It still
requires a 2–63 letter ASCII suffix, a maximum 64-byte local part, 63-byte
domain labels and a 254-byte address. No IDNA conversion or mailbox verification
is performed. Surrounding square brackets remain outside the finding.

`internationalPhone@v2` recognizes a literal `(0)` after +31, +33, +44 or
+49 and an attached `x` or `X` followed by 1–6 extension digits. The complete
match is redacted. `phoneNumber@v1` also checks local shapes with 7–15 digits
after selected phone labels such as phone, mobile, fax, téléphone, teléfono,
telefon or telefoon. This heuristic needs no default country. A phone label
next to an unrelated numeric reference can produce a false positive. Local
formats without a recognized label can be missed. Its streaming check retains
up to 160 bytes of context for split labels and numbers before grapheme alignment.
`phoneNumber@v2` is opt-in through `contact.phone@v2` or `contact.all@v3`.
It adds English cues such as call, reach, contact number and dial. It recognizes
selected standalone shapes such as `(202) 555-0104`, `202.555.0104`,
`1-202-555-0104` and `0207 555 0104`. Plain digit strings and ordinary
3-3-4 hyphenated local numbers still require a cue. A wrapped calling code
such as `[+1]` is part of the span. Brackets surrounding an entire international
number remain outside. Extensions with x, ext, ext., extension or # and one to
six digits use the same span. Local checks reject selected date shapes,
IPv4 addresses and incomplete groups. Certain reference and order labels
suppress standalone shapes. This can miss actual phones beside such labels.
The rule uses original ASCII digits, a bounded pattern, 48 bytes of lookbehind
aligned to graphemes and a streaming holdback based on maximum pattern length.
Additional false positives are possible on structured identifiers and unmarked
numbers. See [pack selection](PACKS.md#choose-contact-checks).

Version 0.2.0 also offers `moderation.profanityEn@v2` (60 English
terms, including the original 25) and `moderation.all@v2` (the expanded
lexicon plus the original prompt-injection check). Earlier pack references
retain their vocabulary. These checks cannot distinguish abuse from quotation,
reclaimed language or clinical context. See [selection criteria and research
references](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/MODERATION.md)
before upgrading. The detector ID for v2 exclusions/overrides is `profanityEn@v2`.

The experimental `moderation.profanityLiteEn@v2` pack includes the English
v2 keywords, an INT8 spelling model for folded 3–24 letter words and a few
masked or phrase rules. Repeated letters collapse during scoring. Bounded
reporting cues can suppress a quoted variant for the review action only.
Keyword findings are unaffected. Lite v1 still scores 4–24 letter words
without quotation handling. Both revisions default to review for extra
hits, require full snapshots, reject streams and cannot infer intent.
See the [English Lite scope](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/MODERATION.md#english-lite).

Regional and financial rules use the identifier view. Moderation and `termList@v1` rules use the dedicated lexicon view. Contacts, service credentials and app regex rules inspect original text. The separately locked v2 corpus covers selected new examples. No built-in neural weights, OCR or image analysis are bundled in the core binary.

## Streaming holdback modes

A chain of digit groups separated by single spaces or hyphens may remain
buffered until its end. If ambiguous text exceeds the configured holdback
budget, the stream holds. A match crossing a previously emitted boundary
also holds with incomplete coverage. Treat partial output as incomplete.

`StreamSession` (and the Swift `guardStream`, Kotlin `guardStream`, and Flutter `guardStream` / `guardLlmCall` wrappers) evaluates token-by-token streams incrementally inside Rust using dynamic prefix-automaton holdback. Clean prose flushes at extended-grapheme boundaries with minimal latency; candidate prefixes (such as a partial card number, IBAN, PEM header, or email address) stay withheld in Rust until confirmed safe, matched, or finalized at `finish()`.

Two explicit emission trust models are supported via `StreamEmitMode`:

| Mode | Prefix emission behavior | When a terminal hold fires | Best fit |
| --- | --- | --- | --- |
| `RedactInStream` (default) | Emits confirmed safe text and inline-redacted spans (`[REDACTED_...]`) as chunks arrive. | Holds on `block`, `needsReview`, incomplete coverage, cancellation, or limit/deadline exceeded. Sets `hadPartialOutput: true` if earlier chunks were already yielded. | Interactive chat UIs that can replace or retract a message bubble when `Held(hadPartialOutput: true)` arrives. |
| `HoldOnMatch` | Emits confirmed safe prefix text until the first confirmed `redact`, `needsReview`, or `block` finding. | Holds immediately on the first match or failure without emitting the matched span; cancels the upstream token stream automatically. | Strict audit or non-retractable sinks where partial redacted output must not stream after a match. |

Streaming invariants and limits:
- Every chunk is validated as UTF-8 (`push_utf8` buffers 1–3 incomplete trailing UTF-8 sequence bytes across BPE token boundaries and rejects malformed UTF-8 immediately with `InvalidEncoding`).
- Rust `StreamConfig::default_for_plan` and native calls with no config hold back at most 72,768 bytes with `privateKey@v1` or 8,192 bytes otherwise. The invisible run limit is 256 bytes. Flutter's explicit `guardStreamConfig()` helper sets these limits to 73,728 and 1,024 bytes respectively.
- Both default to a 256 KiB session limit, 256 bytes per grapheme and a 1,000 ms deadline per push. An engine admits at most eight concurrent stream sessions.
- Unbounded `customRegex@v1` rules are rejected at `startStream` by default (`UnboundedCustomMode::Reject`), or explicitly buffered until `finish()` (`UnboundedCustomMode::BufferUntilFinish`).
- On `Held`, `cancel()`, `release()`, or engine `shutdown()`, Rust immediately latches a terminal hold and zeroizes holdback buffers on a best-effort basis; the language wrappers cancel the upstream token stream immediately.

Document-level semantic policies require a snapshot. Starting a stream with one returns
`InvalidConfiguration` before releasing text. Use a separate deterministic policy for
the stream and evaluate a completed snapshot before committing the document.

## Local LLM semantic escalation

Policies using `schemaVersion: 3` may declare an optional `semanticEscalation` rule that pairs deterministic Tier-0 rules with a caller-supplied on-device LLM harness (`GuardEscalator` in Swift, Kotlin, and Flutter) without bundling LLM weights or runtime dependencies into the core SDK.

The source API accepts `promptInjection`, `profanity`, `harassment`, `hateSpeech`,
`selfHarm`, `sexualExplicit` and `clinicalContext`. Choose `profanity` for
contextual language checks. The deterministic `moderation.profanityEn@v1`
pack works without any model. Pairing a blocking pack with a model skips
contextual review on word matches. Start with the
[platform guide](https://github.com/dhruv1110/OnDeviceGuard/blob/main/docs/LOCAL_AI.md).

Fail-closed contract and boundaries:
- **Deterministic Tier-0 first:** If a Tier-0 rule returns `block`, Phase 2 is skipped. When `preRedactTier0: true` (default), all Tier-0 matches (including `warn`) are replaced with placeholders before `inputText` is handed to the local model, and Phase 2 is skipped fail-closed (`tier0Incomplete`) if any required Tier-0 rule failed to complete.
- **Pull-time `AdapterProfile` gate:** Policies declare `privacyProfile` (`strictLocal` by default, or `managedServices`). Rust checks the adapter's declared profile on pull *before* releasing `inputText`; a `managedServices` adapter (such as Android ML Kit GenAI / AICore) is rejected with `adapterPolicyMismatch` against a `strictLocal` policy. This is an accidental-misconfiguration guardrail, not cryptographic network isolation against a malicious host or adapter.
- **Zero silent truncation:** Inputs exceeding `maxInputBytes` (1–32,768 UTF-8 bytes; default 8,192) fail closed with `semanticInputLimit` rather than truncating trailing content.
- **Rust-enforced deadlines and concurrency:** The Rust worker thread enforces `timeoutMs` (100–15,000 ms; default 3,000 ms) via `recv_timeout` and bounds in-flight escalations (`1..=8`; default 2), freeing snapshots promptly even if a host adapter hangs.
- **Strict verdict validation:** Verdicts are capped at 8 KiB, bound to a random 128-bit `requestNonce`, require exact category coverage (no missing, duplicate, or extra categories), and use a mutually exclusive `Discrete { flagged }` or `Scored { score }` union. Malformed JSON, nonce mismatches, or out-of-range scores fail closed.
- **OS safety refusals:** Built-in vendor guardrails (e.g., Apple Foundation Models `guardrailViolation`) report `adapterSafetyRefusal`, handled explicitly via `onSafetyRefusal` (`needsReview` default, `block`, or `useOnUnavailable`) and never silently bypassed by `GuardEscalator.fallback(...)`.
- **Honest limitations:** Semantic judgments depend entirely on the caller's chosen local model and prompt template. Per-request nonce delimiters (`buildIsolatedInput()`) and constrained decoding reduce formatting errors, but do **not** eliminate adaptive prompt injection or misclassification in small local LLMs. Always pair semantic escalation with deterministic Tier-0 rules. See [docs/recipes/README.md](recipes/README.md) for copy-paste harness integrations.


### Experimental compact classifier

Set `compactModelJson` on the semantic rule in Dart, Kotlin or Swift to the UTF-8
contents of a reviewed model file. At the Rust boundary this selects
`trigger: {"type":"compactCascade","model":"<serialized model>"}`. Ordinary rules
continue to call the host adapter. The model is private policy data and is never
included in plan descriptions, diagnostics or the shipped SDK.

The portable CPU classifier runs on the same bounded, optionally scrubbed input
that would be offered to the host. Each requested category must have exactly one
matching head in request order. A singleton prediction for every category completes
the semantic rule in Rust. Flagged predictions use the existing on-match action and
`compactClassifier` evidence. Empty or ambiguous sets and inputs under three bytes
require the full host check. Invalid models fail policy compilation. A missing,
canceled or failed required host check cannot approve a submission.

Calibration is specific to the trained weights, quantization, input preparation,
category and delegate. Use disjoint representative training, calibration and evaluation
data. A model trained on synthetic examples is suitable only for testing plumbing.
The model document is limited to 256 KiB within the existing 512 KiB policy limit.

## Workflow limits

The eight preset packs compose existing rules. None guarantees compliance, child safety,
PII removal or prompt safety. Inspect their exact dependencies in the
[capability inventory](agents/capabilities.json). Granular English and the Hindi,
Hinglish and Spanish vocabularies are opt-in lexical screens. They miss paraphrases,
unlisted inflections, code switching and many spellings. Benign quotations can match.
Semantic category-specific scores require a separately evaluated adapter.

Workflow JSON checks cover decoded scalar values, keys and direct member context.
No reconstruction across fields, base64 decoding, nested document parsing inside
strings or schema-specific validation is implied. Pseudonyms preserve linkability
within a scope. Local restoration returns sensitive text. Comparison samples are
paired locally and cannot establish coverage beyond the selected sample.
