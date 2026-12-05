# Security and privacy

The deterministic core has no networking, filesystem persistence, analytics or model download code. Runtime diagnostics are an allowlist: schema/core version, profile, aggregate execution counts/timing, retained byte/snapshot counts and closing state. Raw matches, input hashes, paths, caller policy labels and arbitrary provider exception text are excluded. Findings contain spans and detector evidence codes; they do not contain matching substrings.

Native Flutter adapters convert errors to content-free codes before Pigeon serializes them. Do not add automatic logging of policy records, inputs, platform exceptions or result debug descriptions. The host application, dependencies and operating system remain separate trust boundaries. Local processing does not establish HIPAA, GDPR, PCI or store compliance.

The threat model covers accidental outbound disclosure and predictable integration mistakes. An attacker who controls the process, host policy, device or application binary can bypass an in-process SDK. Heuristics have false positives and false negatives. Required incomplete coverage must fail closed to review/block in the integrating flow. Off-device uploads must use approved content derived from the evaluated snapshot, not a later edited UI buffer.

Do not report vulnerabilities containing live credentials or personal data. Until a repository-specific private reporting channel exists, obtain the maintainer's preferred private channel through the verified `dhruv1110` profile. Publication is gated on configuring private vulnerability reporting and a response owner. Avoid public issues with exploit material before coordination.

Before release, perform process-level egress/log capture with synthetic sentinel inputs, native race/sanitizer review, minimum-OS/physical-device checks and independent security review. Unit tests and source inspection alone do not establish absence of egress in the final host application. Production qualification remains pending.
