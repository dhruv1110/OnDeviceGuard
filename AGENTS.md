# Repository guidance

Applies to the whole repository. Start with [CONTRIBUTING.md](CONTRIBUTING.md)
for task-specific checks and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for source ownership.

- Rust in `crates/engine` owns detection, policy decisions, normalization and span mapping.
  Native and Flutter adapters handle transport and lifetime; keep policy behavior in Rust.
- Read [docs/COVERAGE.md](docs/COVERAGE.md) and [SECURITY.md](SECURITY.md) before changing
  behavior. Incomplete, failed or canceled checks must never become approval or expose redacted text.
- Preserve bounded admission, content-free errors/diagnostics, explicit cancellation/release,
  and shutdown that waits for worker exit. Never log input, matches, policies or native exception text.
- Regenerate UniFFI and Pigeon outputs with the pinned commands in the architecture guide.
  `generated/TextAccess.swift`, `generated/PackAccess.swift`, `generated/StreamAccess.swift`,
  `generated/EscalatorAccess.swift` and `generated/NoticeAccess.swift` are handwritten exceptions.
  Do not reformat generated bindings or change enum order as a cosmetic edit.
- The canonical corpus is `fixtures/contract-v1.json`; its hash and Rust/Flutter copies are checked.
  Treat intentional contract changes as reviewed corpus/version changes, not fixture cleanup.
- Keep `.local/`, `.tools/`, native build products and private working documents untracked.
  Use synthetic inputs in tests and public examples.
- Preserve dependency pins, license/provenance checks, security audits and publication gates.
  Source-only tests do not qualify distribution artifacts; preparation tools never upload.
  Explicit CD uploads belong in `tools/publish_release.py`, with GitHub orchestration in `tools/cd_release.py`.
- Keep `test_apps/` (Flutter, iOS, Android) and `site/` (plus `README.md` and `docs/`) updated
  in every feature PR so manual test labs and public documentation never drift from SDK capabilities.
- Run the smallest relevant contributor lane, then the additional native/producer checks required
  by the changed boundary. Report which checks ran and any qualification that remains unverified.
