# Connect an on-device model

**[Start with the platform guide](../LOCAL_AI.md)** for installation, two-category checks, model delivery, fallback and testing. You can also filter English profanity and fixed injection phrases with [packs](../PACKS.md) alone.

These are examples for app-owned adapters. OnDeviceGuard includes the callback contract and compact CPU evaluator. You supply the runtime, weights, instructions and validation data for an LLM. Confirm compatibility with your pinned provider version and hardware.

Rust remains authoritative for:
- Tier-0 deterministic scanning and `preRedactTier0` scrubbing before text reaches the LLM
- Pull-time `AdapterProfile` verification (`strictLocal` vs. `managedServices`)
- Zero silent truncation (`maxInputBytes` fail-closed at `semanticInputLimit`)
- Nonce-bound 8 KiB strict verdict validation (`Discrete` or `Scored`)
- Rust-owned worker timeout sweeping (`timeoutMs`) and bounded in-flight escalation concurrency

## Available Recipes

| Harness | Platform | Declared `AdapterProfile` | Verdict Kind | Recipe |
| --- | --- | --- | --- | --- |
| Apple Foundation Models (`@Generable`) | iOS 26+ / macOS 26+ (Swift) | `strictLocal` | `Discrete` | [apple-foundation-models.md](apple-foundation-models.md) |
| Android ML Kit GenAI / AICore | Android (Kotlin) | `managedServices` | `Discrete` | [android-mlkit-genai.md](android-mlkit-genai.md) |
| LiteRT-LM | Android or a Flutter native bridge | `strictLocal` | `Discrete` | [litert-lm.md](litert-lm.md) |
| `llama.cpp` + constrained output | App-provided native bindings | `strictLocal` | `Scored` | [llamacpp-gbnf.md](llamacpp-gbnf.md) |

## Chaining Harnesses with `GuardEscalator.fallback`

When targeting devices across OS generations (for example, Apple Foundation Models on iOS 26+ falling back to a local `llama.cpp` or LiteRT-LM model on older devices), chain escalators with `FallbackGuardEscalator` (Swift) / `GuardEscalator.fallback([...])` (Kotlin & Flutter):

- **Fallthrough rules:** Only runtime unavailability (`adapterUnavailable`, `adapterMemoryLimit`, `adapterBusy`) falls through to the next adapter.
- **Never bypassed:** `adapterSafetyRefusal`, `adapterTimeout`, `adapterCanceled`, and `adapterPolicyMismatch` propagate immediately so a secondary model can never override a safety refusal or timeout.
- **Fail-closed privacy profile:** The combined profile is `strictLocal` *only* when every adapter in the chain declares `strictLocal`; including any `managedServices` adapter degrades the combined profile to `managedServices`.

## Security Checklist for Custom Adapters

1. **Never log** `request.inputText`, prompt strings, raw LLM completions, or raw provider exceptions.
2. Wrap `request.inputText` using `request.buildIsolatedInput()` so untrusted user text stays inside per-request nonce-bound delimiters.
3. Map every OS/runtime error strictly to the closed `AdapterFailureReason` enum (especially vendor safety refusals → `adapterSafetyRefusal`).
4. Do **not** run semantic escalation on every keystroke (`GuardTrigger.live`); reserve it for submission, blur, or explicit AI prompt/response boundaries.
