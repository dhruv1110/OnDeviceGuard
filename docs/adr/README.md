# Architecture Decision Records (ADRs)

This directory records major architectural and algorithmic decisions for OnDeviceGuard
before implementation, including problem statements, formal safety invariants, rejected
alternatives, and verification criteria.

| ADR | Title | Status | Target |
| --- | --- | --- | --- |
| [ADR-001](0001-streaming-holdback-engine.md) | Sound Dynamic Prefix-Automaton Streaming Holdback Engine (`GuardrailStreamSession`) | Implemented | `0.2.0` |
| [ADR-002](0002-local-llm-escalation-and-harness-adapters.md) | Fail-Closed `LocalLlmEscalator` Contract, Thin Harness Recipes & Conformal Cascade Path | Phase 1 Implemented (`0.2.0`); Phase 2 experimental CPU path available, mobile delegates pending | `0.2.0` / `0.3.0` |

See [ARCHITECTURE.md](../ARCHITECTURE.md) for current source ownership,
[COVERAGE.md](../COVERAGE.md) for detector and lifetime semantics, and
[SECURITY.md](../../SECURITY.md) for trust boundaries.
