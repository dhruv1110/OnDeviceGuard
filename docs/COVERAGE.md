# Detector coverage and result handling

Start with the five default checks below. For email, international phone
numbers, regional IDs and additional credentials, see [opt-in packs](#opt-in-pack-contract).
These checks identify possible matches. They cannot confirm issuance, account
existence, credential validity or whether a key can be decoded.

[Normalization and offsets](#normalization-and-offsets) ·
[Decisions and artifacts](#decisions-and-artifacts) ·
[Resource defaults](#resource-defaults)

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
| Contacts | ASCII email, dotted domain, no quoted local part. Phones require a leading plus sign, 7–15 digits, balanced parentheses and a supported calling code. Length heuristics can reject valid numbers. No national-format guessing. |
| Service credentials | Selected prefixed keys and identifiers, assigned cloud keys, supported database URI passwords, Basic and Bearer headers, JWT shapes, webhooks and the legacy PEM and PAT rules. AWS access key IDs and Twilio key IDs alone do not prove secret exposure. Keys without recognized structure or context can pass. |
| Labeled secrets | Separate opt-in. Selected single-line assignment labels with colon or equals, quoted or unquoted values. Skips selected placeholders. Unterminated quoted values and oversized candidates hold required coverage. This is a heuristic, with no general parser for source code, shell or nested documents. |

Supported calling codes in this revision are 1, 7, 20, 27, 30, 31, 32, 33, 34, 36, 39, 40, 41, 43, 44, 45, 46, 47, 48, 49, 51, 52, 54, 55, 56, 60, 61, 62, 63, 64, 65, 66, 81, 82, 84, 86, 90, 91, 92, 351, 353, 358, 380, 420, 852, 853, 880, 886, 966, 971, 972, 973 and 974. Local numbers, extension text, obfuscated digits and other regions may be missed.

Regional and financial rules use the identifier view. Contacts, service credentials and app regex rules inspect original text. The separately locked v2 corpus covers selected new examples. No AI, screenshot text, image or semantic analysis is included.
