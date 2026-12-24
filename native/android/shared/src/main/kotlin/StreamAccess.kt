package io.github.dhruv1110.ondeviceguard

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.flow

/** Controls how a prompt is guarded before invoking a streaming LLM call. */
enum class GuardPromptMode {
    /** Fails closed if any rule matches or cannot complete (`!report.canSubmit`). */
    BLOCK,

    /**
     * Redacts matched findings (`complete/redact`) before invoking the LLM;
     * holds on `block`, `needsReview`, `warn`, or incomplete coverage.
     */
    REDACT,
}

/**
 * Incremental or terminal event emitted by [guardStream] and [guardLlmCall].
 * Never log chunk text or raw reports.
 */
sealed class GuardStreamEvent {
    /** Confirmed safe or inline-redacted text prefix emitted from the Rust holdback window. */
    data class Chunk(
        val text: String,
        val withheldUtf8: Int,
        val emittedUtf8: Int,
        val findingsCount: Int,
    ) : GuardStreamEvent() {
        override fun toString(): String =
            "GuardStreamEvent.Chunk(withheldUtf8=$withheldUtf8, emittedUtf8=$emittedUtf8, findingsCount=$findingsCount)"
    }

    /** Terminal hold event. Upstream LLM token flow collection is canceled automatically. */
    data class Held(
        val report: PackReport,
        val hadPartialOutput: Boolean,
    ) : GuardStreamEvent() {
        override fun toString(): String =
            "GuardStreamEvent.Held(status=${report.status}, action=${report.action}, hadPartialOutput=$hadPartialOutput)"
    }

    /** Terminal completion event emitted after all buffered holdback bytes are flushed. */
    data class Completed(
        val report: PackReport,
        val hadPartialOutput: Boolean,
    ) : GuardStreamEvent() {
        override fun toString(): String =
            "GuardStreamEvent.Completed(status=${report.status}, action=${report.action}, hadPartialOutput=$hadPartialOutput)"
    }
}

/** Ergonomic Int-based `StreamConfig` factory with core defaults. */
fun defaultStreamConfig(
    emitMode: StreamEmitMode = StreamEmitMode.REDACT_IN_STREAM,
    perPushDeadlineMs: Int = 1_000,
    maxSessionBytes: Int = 262_144,
    maxHoldbackBytes: Int = 73_728,
    maxInvisibleRunBytes: Int = 1_024,
    maxGraphemeBytes: Int = 256,
    unboundedCustomMode: UnboundedCustomMode = UnboundedCustomMode.REJECT,
): StreamConfig {
    fun checked(value: Int, reason: String): UInt {
        if (value <= 0) throw GuardException.InvalidConfiguration(reason)
        return value.toUInt()
    }
    return StreamConfig(
        emitMode = emitMode,
        perPushDeadlineMs = checked(perPushDeadlineMs, "perPushDeadlineMsOutOfRange"),
        maxSessionBytes = checked(maxSessionBytes, "maxSessionBytesOutOfRange"),
        maxHoldbackBytes = checked(maxHoldbackBytes, "maxHoldbackBytesOutOfRange"),
        maxInvisibleRunBytes = checked(maxInvisibleRunBytes, "maxInvisibleRunBytesOutOfRange"),
        maxGraphemeBytes = checked(maxGraphemeBytes, "maxGraphemeBytesOutOfRange"),
        unboundedCustomMode = unboundedCustomMode,
    )
}

private class StreamHeldAbort : CancellationException("streamHeld")

/** Opens a low-level Rust-owned [StreamSession] backed by this session's compiled policy. */
fun GuardTextSession.startStream(config: StreamConfig? = null): StreamSession =
    openStreamSession(config)

/**
 * Wraps any cold/hot Kotlin [Flow] of UTF-8 token strings through the Rust dynamic holdback engine.
 *
 * Immediately cancels upstream flow collection on [GuardStreamEvent.Held] or downstream collector
 * cancellation, and always releases and destroys native holdback buffers on exit.
 */
fun GuardTextSession.guardStream(
    tokens: Flow<String>,
    config: StreamConfig? = null,
): Flow<GuardStreamEvent> = flow {
    currentCoroutineContext().ensureActive()
    val session = startStream(config)
    var emittedAny = false
    var held = false
    try {
        try {
            tokens.collect { chunk ->
                currentCoroutineContext().ensureActive()
                val step = session.pushText(chunk)
                if (step.held) {
                    val rawJson = step.reportJson ?: throw GuardException.InvalidReference()
                    val report = PackReport.fromJson(rawJson)
                    held = true
                    emit(GuardStreamEvent.Held(report, step.hadPartialOutput || emittedAny))
                    throw StreamHeldAbort()
                }
                if (step.text.isNotEmpty()) {
                    emittedAny = true
                    emit(
                        GuardStreamEvent.Chunk(
                            text = step.text,
                            withheldUtf8 = step.withheldUtf8.toInt(),
                            emittedUtf8 = step.emittedUtf8.toInt(),
                            findingsCount = step.findingsCount.toInt(),
                        ),
                    )
                }
            }
        } catch (_: StreamHeldAbort) {
            return@flow
        }
        if (!held) {
            currentCoroutineContext().ensureActive()
            val fin = session.finish()
            val report = PackReport.fromJson(fin.reportJson)
            if (fin.held) {
                emit(GuardStreamEvent.Held(report, fin.hadPartialOutput || emittedAny))
            } else {
                if (fin.emittedText.isNotEmpty()) {
                    emittedAny = true
                    emit(
                        GuardStreamEvent.Chunk(
                            text = fin.emittedText,
                            withheldUtf8 = 0,
                            emittedUtf8 = 0,
                            findingsCount = report.findings.size,
                        ),
                    )
                }
                emit(GuardStreamEvent.Completed(report, fin.hadPartialOutput || emittedAny))
            }
        }
    } catch (error: Throwable) {
        try {
            session.cancel()
        } catch (_: Throwable) {
            // Best-effort cancellation before release.
        }
        throw error
    } finally {
        try {
            session.release()
        } finally {
            session.destroy()
        }
    }
}

/**
 * Guards an outgoing [prompt] according to [promptMode] and streams the LLM's response
 * through [guardStream]. Never invokes [invoke] if the prompt fails the policy check.
 */
fun GuardTextSession.guardLlmCall(
    prompt: String,
    promptMode: GuardPromptMode = GuardPromptMode.REDACT,
    config: StreamConfig? = null,
    invoke: (String) -> Flow<String>,
): Flow<GuardStreamEvent> = flow {
    val safePrompt = when (promptMode) {
        GuardPromptMode.BLOCK -> {
            val report = evaluateReport(prompt)
            if (!report.canSubmit) {
                emit(GuardStreamEvent.Held(report, hadPartialOutput = false))
                return@flow
            }
            prompt
        }
        GuardPromptMode.REDACT -> {
            val outcome = redact(prompt)
            when {
                outcome.report.canSubmit -> prompt
                outcome.redactedText != null -> outcome.redactedText
                else -> {
                    emit(GuardStreamEvent.Held(outcome.report, hadPartialOutput = false))
                    return@flow
                }
            }
        }
    }
    emitAll(guardStream(invoke(safePrompt), config))
}
