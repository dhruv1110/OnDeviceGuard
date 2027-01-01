# Security and privacy

The deterministic core has no networking, filesystem persistence, analytics or model download code. Runtime diagnostics are an allowlist: schema/core version, profile, aggregate execution/queue-wait counts and timing (including aggregate incomplete, canceled and busy-rejection counts), live queued/unreleased job counts, retained byte/snapshot counts and closing state. Raw matches, input hashes, paths, caller policy labels and arbitrary provider exception text are excluded. Findings contain spans and detector evidence codes; they do not contain matching substrings.

[Local impact metrics](docs/WORKFLOWS.md#local-impact-metrics) are a separate,
in-memory snapshot of fixed operation counts. The SDK keeps no event history,
persists no totals and makes no telemetry requests. Counts can still reveal
activity in a small group. Keep them local and do not log per-event deltas.

Native Flutter adapters convert errors to content-free codes before Pigeon serializes them. Do not add automatic logging of policy records, inputs, platform exceptions or result debug descriptions. The host application, dependencies and operating system remain separate trust boundaries. Local processing does not establish HIPAA, GDPR, PCI or store compliance.

Debug initialization may print a fixed, content-free developer feedback notice once per
process. It contains only the project's feedback and GitHub links; it never opens a link,
collects an identifier or sends telemetry. Standard release builds do not print the notice.

The threat model covers accidental outbound disclosure and predictable integration mistakes. An attacker who controls the process, host policy, device or application binary can bypass an in-process SDK. Heuristics have false positives and false negatives. Required incomplete coverage must fail closed to review/block in the integrating flow. Off-device uploads must use approved content derived from the evaluated snapshot, not a later edited UI buffer.

Report vulnerabilities using [GitHub private vulnerability reporting](https://github.com/dhruv1110/OnDeviceGuard/security/advisories/new). This repository has private reporting enabled; preparation checks reverify its status before release. If the private reporting form is unavailable, request a private channel through the verified `dhruv1110` profile without disclosing exploit details. Do not include live credentials or personal data, or disclose exploit material in a public issue. The repository maintainer coordinates triage; no response-time guarantee is established.

The producer includes a synthetic Rust-core process probe under macOS network denial, with interposed network API calls and a positive control. It checks captured output for synthetic inputs. CD additionally requires scoped candidate-specific iOS simulator and Android 16 KB emulator test-host egress/log observations with positive controls. Its explicit hosted profile applies to beta and stable releases and never implies physical-device qualification. The standalone physical profile retains its physical evidence gates. These checks do not qualify other integrating hosts or rule out every networking API or OS-mediated side channel. See [release qualification](docs/RELEASING.md). Sanitizer and external expert review remain additional qualification work; no independent certification is claimed.

## Local policy packs

Treat app pack definitions, compiled descriptions, reports, field names and callback values
as private. Restrict definitions to reviewed application data. The SDK loads no executable
extensions or downloaded rules. Do not fetch policies from untrusted input. Pin revisions
and review each update, especially exclusions and allowlists. Every app path must enforce
its own save or send boundary. Widget feedback alone cannot intercept unguarded operations.


The experimental English Lite pack ships fixed INT8 spelling coefficients
generated from project-authored synthetic tokens. Only the selected pack scores
tokens. No training examples, benchmark corpus or calibration records are
required at runtime. Model matches can be false alarms. A model miss cannot
clear a keyword finding. See [scope and limits](docs/MODERATION.md#english-lite).

## Optional semantic adapters

Only load reviewed local classifier parameters and calibration data. An incorrect
model can misclassify input even when its shape is valid. Nonce delimiters and
constrained decoding cannot prevent every prompt injection. The host controls
adapter privacy, network access and logs. Never put benchmark models, labeled
input, calibration sets or signing keys in distribution artifacts. The local
benchmark subprocess is separate from the SDK and is intended for approved data.
