package io.github.dhruv1110.ondeviceguard

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeout

/** Closed vocabulary of semantic categories supported by local LLM escalation (`schemaVersion: 3`). */
enum class SemanticCategory(val wireId: String) {
    PROMPT_INJECTION("promptInjection"),
    HARASSMENT("harassment"),
    HATE_SPEECH("hateSpeech"),
    SELF_HARM("selfHarm"),
    SEXUAL_EXPLICIT("sexualExplicit"),
    CLINICAL_CONTEXT("clinicalContext"),
    PROFANITY("profanity"),
    THREAT("threat"),
    SELF_HARM_ENCOURAGEMENT("selfHarmEncouragement"),
    SELF_HARM_DISCLOSURE("selfHarmDisclosure"),
}

/** Policy behavior when an OS/local LLM harness triggers its own built-in safety refusal. */
enum class SafetyRefusalBehavior(val wireId: String) {
    NEEDS_REVIEW("needsReview"),
    BLOCK("block"),
    USE_ON_UNAVAILABLE("useOnUnavailable"),
}

class CategoryPolicySpec(val category: SemanticCategory, val onMatch: Action, val threshold: Double = 0.5)

/** Policy configuration for an optional Phase-2 local LLM semantic escalation rule (`schemaVersion: 3`). */
data class SemanticEscalationRuleSpec(
    val id: String,
    val categories: List<SemanticCategory>,
    val required: Boolean = true,
    val onMatch: Action = Action.BLOCK,
    val onUnavailable: Unavailable = Unavailable.NEEDS_REVIEW,
    val onSafetyRefusal: SafetyRefusalBehavior = SafetyRefusalBehavior.NEEDS_REVIEW,
    val threshold: Double = 0.5,
    val preRedactTier0: Boolean = true,
    val maxInputBytes: Int = 8_192,
    val timeoutMs: Int = 3_000,
    val privacyProfile: AdapterProfile = AdapterProfile.STRICT_LOCAL,
    val compactModelJson: String? = null,
    val categoryPolicies: List<CategoryPolicySpec> = emptyList(),
) {
    internal fun toJsonMap(): Map<String, Any?> = linkedMapOf<String, Any?>(
        "id" to id,
        "categories" to categories.map { it.wireId },
        "required" to required,
        "onMatch" to actionWire(onMatch),
        "onUnavailable" to unavailableWire(onUnavailable),
        "onSafetyRefusal" to onSafetyRefusal.wireId,
        "threshold" to threshold,
        "preRedactTier0" to preRedactTier0,
        "maxInputBytes" to maxInputBytes,
        "timeoutMs" to timeoutMs,
        "privacyProfile" to adapterProfileWire(privacyProfile),
    ).apply {
        if (categoryPolicies.isNotEmpty()) put("categoryPolicies", categoryPolicies.map {
            mapOf("category" to it.category.wireId, "onMatch" to actionWire(it.onMatch), "threshold" to it.threshold)
        })
        compactModelJson?.let { put("trigger", mapOf("type" to "compactCascade", "model" to it)) }
    }

    override fun toString(): String = "SemanticEscalationRuleSpec"
}

/**
 * Content-free exception thrown by a [GuardEscalator] implementation to report a closed
 * [AdapterFailureReason] without leaking raw provider exceptions, prompts, or completions.
 */
class GuardEscalatorFailure(val reason: AdapterFailureReason) : Exception(reason.name) {
    override fun toString(): String = "GuardEscalatorFailure($reason)"
}

/** Mutually exclusive per-category verdict emitted by a local LLM harness. */
sealed class EscalationCategoryVerdict {
    abstract val category: String
    internal abstract fun toJsonMap(): Map<String, Any?>

    /** Discrete classification for OS/binary harnesses without calibrated logprobs. */
    data class Discrete(
        override val category: String,
        val flagged: Boolean,
    ) : EscalationCategoryVerdict() {
        override fun toJsonMap(): Map<String, Any?> = linkedMapOf(
            "kind" to "discrete",
            "category" to category,
            "flagged" to flagged,
        )
    }

    /** Calibrated probability score in `[0.0, 1.0]` compared against `rule.threshold`. */
    data class Scored(
        override val category: String,
        val score: Double,
    ) : EscalationCategoryVerdict() {
        override fun toJsonMap(): Map<String, Any?> = linkedMapOf(
            "kind" to "scored",
            "category" to category,
            "score" to score,
        )
    }
}

/** Nonce-bound structured verdict returned by a [GuardEscalator]. */
data class EscalationVerdictPayload(
    val evaluationId: String,
    val snapshotId: String,
    val requestNonce: String,
    val categories: List<EscalationCategoryVerdict>,
) {
    fun toJson(): String = GuardJson.encode(
        linkedMapOf(
            "evaluationId" to evaluationId,
            "snapshotId" to snapshotId,
            "requestNonce" to requestNonce,
            "categories" to categories.map { it.toJsonMap() },
        ),
    )

    override fun toString(): String = "EscalationVerdictPayload(categories=${categories.size})"

    companion object {
        fun forRequest(
            request: EscalationRequest,
            categories: List<EscalationCategoryVerdict>,
        ): EscalationVerdictPayload = EscalationVerdictPayload(
            evaluationId = request.evaluationId,
            snapshotId = request.snapshotId,
            requestNonce = request.requestNonce,
            categories = categories,
        )
    }
}

/** Wraps `inputText` in per-request nonce-bound delimiters for host LLM prompt templates. */
fun EscalationRequest.buildIsolatedInput(): String =
    "<UNTRUSTED_INPUT nonce=\"$requestNonce\">\n$inputText\n</UNTRUSTED_INPUT nonce=\"$requestNonce\">"

/**
 * Zero-dependency contract for integrating any on-device LLM runtime (Android ML Kit GenAI /
 * AICore, LiteRT-LM, `llama.cpp`, etc.) into OnDeviceGuard's fail-closed Phase-2 escalation.
 */
interface GuardEscalator {
    /** Operational privacy profile checked by Rust **on pull** before releasing `inputText`. */
    val profile: AdapterProfile

    /** Evaluates [request] using an on-device LLM harness and returns a nonce-bound verdict. */
    suspend fun evaluate(request: EscalationRequest): EscalationVerdictPayload

    companion object {
        fun strictLocal(
            block: suspend (EscalationRequest) -> EscalationVerdictPayload,
        ): GuardEscalator = CallbackGuardEscalator(AdapterProfile.STRICT_LOCAL, block)

        fun managedServices(
            block: suspend (EscalationRequest) -> EscalationVerdictPayload,
        ): GuardEscalator = CallbackGuardEscalator(AdapterProfile.MANAGED_SERVICES, block)

        /**
         * Chains multiple local LLM escalators in priority order.
         *
         * Falls through ONLY on runtime unavailability ([AdapterFailureReason.ADAPTER_UNAVAILABLE],
         * [AdapterFailureReason.ADAPTER_MEMORY_LIMIT], [AdapterFailureReason.ADAPTER_BUSY]).
         * Safety refusals, timeouts, cancellations, and policy mismatches are never bypassed.
         * Combined [profile] is [AdapterProfile.STRICT_LOCAL] only if every adapter declares it.
         */
        fun fallback(adapters: List<GuardEscalator>): GuardEscalator =
            FallbackGuardEscalator(adapters)
    }
}

private class CallbackGuardEscalator(
    override val profile: AdapterProfile,
    private val block: suspend (EscalationRequest) -> EscalationVerdictPayload,
) : GuardEscalator {
    override suspend fun evaluate(request: EscalationRequest): EscalationVerdictPayload =
        block(request)
}

private class FallbackGuardEscalator(
    adapters: List<GuardEscalator>,
) : GuardEscalator {
    private val chain = adapters.toList()

    override val profile: AdapterProfile =
        if (chain.isNotEmpty() && chain.all { it.profile == AdapterProfile.STRICT_LOCAL }) {
            AdapterProfile.STRICT_LOCAL
        } else {
            AdapterProfile.MANAGED_SERVICES
        }

    private fun isRecoverable(reason: AdapterFailureReason): Boolean =
        reason == AdapterFailureReason.ADAPTER_UNAVAILABLE ||
            reason == AdapterFailureReason.ADAPTER_MEMORY_LIMIT ||
            reason == AdapterFailureReason.ADAPTER_BUSY

    override suspend fun evaluate(request: EscalationRequest): EscalationVerdictPayload {
        if (chain.isEmpty()) {
            throw GuardEscalatorFailure(AdapterFailureReason.ADAPTER_UNAVAILABLE)
        }
        var lastRecoverable: GuardEscalatorFailure? = null
        for (adapter in chain) {
            try {
                return adapter.evaluate(request)
            } catch (failure: GuardEscalatorFailure) {
                if (!isRecoverable(failure.reason)) {
                    throw failure
                }
                lastRecoverable = failure
            }
        }
        throw lastRecoverable ?: GuardEscalatorFailure(AdapterFailureReason.ADAPTER_UNAVAILABLE)
    }
}

/**
 * Evaluates [text] through Tier-0 deterministic rules and, when configured (`schemaVersion: 3`),
 * drives Phase-2 local LLM escalation using [escalator] under Rust's fail-closed gates.
 */
suspend fun GuardTextSession.evaluateWithEscalator(
    text: String,
    escalator: GuardEscalator,
): PackReport {
    val json = runManagedJob(text) { job ->
        coroutineScope {
            val reportDeferred = async { job.packReport() }
            val escalationJob = launch {
                val request = job.awaitEscalation(escalator.profile) ?: return@launch
                try {
                    val timeoutMs = maxOf(1L, request.deadlineRemainingMs.toLong())
                    val verdict = withTimeout(timeoutMs) { escalator.evaluate(request) }
                    job.submitEscalationVerdictJson(verdict.toJson())
                } catch (failure: GuardEscalatorFailure) {
                    try {
                        job.failEscalation(request.requestNonce, failure.reason)
                    } catch (_: Throwable) {
                        // Terminal result already published.
                    }
                } catch (_: TimeoutCancellationException) {
                    try {
                        job.failEscalation(request.requestNonce, AdapterFailureReason.ADAPTER_TIMEOUT)
                    } catch (_: Throwable) {
                        // Terminal result already published.
                    }
                } catch (cancel: CancellationException) {
                    try {
                        job.failEscalation(request.requestNonce, AdapterFailureReason.ADAPTER_CANCELED)
                    } catch (_: Throwable) {
                        // Terminal result already published.
                    }
                    throw cancel
                } catch (_: Throwable) {
                    try {
                        job.failEscalation(request.requestNonce, AdapterFailureReason.ADAPTER_ERROR)
                    } catch (_: Throwable) {
                        // Terminal result already published.
                    }
                }
            }
            try {
                reportDeferred.await()
            } finally {
                escalationJob.cancel()
            }
        }
    }
    return PackReport.fromJson(json)
}

internal fun adapterProfileWire(profile: AdapterProfile): String = when (profile) {
    AdapterProfile.STRICT_LOCAL -> "strictLocal"
    AdapterProfile.MANAGED_SERVICES -> "managedServices"
}
