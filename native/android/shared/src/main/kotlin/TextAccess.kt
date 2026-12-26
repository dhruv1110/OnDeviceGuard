package io.github.dhruv1110.ondeviceguard

import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive

/**
 * Transport preflight + zero-boxing checked UTF-8 encoding.
 * Rejects unpaired UTF-16 surrogates (`InvalidEncoding`) and oversized inputs (`InputTooLarge`)
 * before invoking Rust `captureUtf8`, which remains authoritative for validation and detection.
 */
private fun checkedUtf8Size(text: String, limit: Int): Int {
    if (text.length > limit) throw GuardException.InputTooLarge()
    var bytes = 0
    var index = 0
    while (index < text.length) {
        val unit = text[index].code
        bytes += when {
            unit < 0x80 -> 1
            unit < 0x800 -> 2
            unit in 0xd800..0xdbff -> {
                if (index + 1 >= text.length || text[index + 1].code !in 0xdc00..0xdfff) {
                    throw GuardException.InvalidEncoding()
                }
                index += 1
                4
            }
            unit in 0xdc00..0xdfff -> throw GuardException.InvalidEncoding()
            else -> 3
        }
        if (bytes > limit) throw GuardException.InputTooLarge()
        index += 1
    }
    return bytes
}

/** Validate and encode a snapshot without allocating a boxed byte list. */
fun GuardEngine.captureText(text: String): TextSnapshot {
    val out = ByteArray(checkedUtf8Size(text, maxInputBytes().toInt()))
    var outPos = 0
    var index = 0
    while (index < text.length) {
        val unit = text[index].code
        when {
            unit < 0x80 -> out[outPos++] = unit.toByte()
            unit < 0x800 -> {
                out[outPos++] = (0xC0 or (unit shr 6)).toByte()
                out[outPos++] = (0x80 or (unit and 0x3F)).toByte()
            }
            unit in 0xd800..0xdbff -> {
                val low = text[++index].code
                val cp = 0x10000 + (((unit - 0xD800) shl 10) or (low - 0xDC00))
                out[outPos++] = (0xF0 or (cp shr 18)).toByte()
                out[outPos++] = (0x80 or ((cp shr 12) and 0x3F)).toByte()
                out[outPos++] = (0x80 or ((cp shr 6) and 0x3F)).toByte()
                out[outPos++] = (0x80 or (cp and 0x3F)).toByte()
            }
            else -> {
                out[outPos++] = (0xE0 or (unit shr 12)).toByte()
                out[outPos++] = (0x80 or ((unit shr 6) and 0x3F)).toByte()
                out[outPos++] = (0x80 or (unit and 0x3F)).toByte()
            }
        }
        index += 1
    }
    return captureUtf8(out)
}

/** Reuse a compiled plan. Close the session before shutting down its engine. */
class GuardTextSession internal constructor(
    private val engine: GuardEngine,
    private val policy: ValidatedPolicy,
) : GuardTextSessionInterface {
    private var closed = false
    private val active = mutableSetOf<EvaluationHandle>()

    @Synchronized
    fun start(text: String): EvaluationHandle {
        if (closed) throw GuardException.Closed()
        val snapshot = engine.captureText(text)
        return try {
            engine.startText(snapshot, policy)
        } finally {
            try { snapshot.release() } finally { snapshot.destroy() }
        }
    }

    @Synchronized
    internal fun openStreamSession(config: StreamConfig?): StreamSession {
        if (closed) throw GuardException.Closed()
        return engine.startStream(policy, config)
    }

    internal suspend fun <T> runManagedJob(text: String, read: suspend (EvaluationHandle) -> T): T =
        managed(text, read)

    private suspend fun <T> managed(text: String, read: suspend (EvaluationHandle) -> T): T {
        currentCoroutineContext().ensureActive()
        val job = synchronized(this) { start(text).also { active.add(it) } }
        return try {
            read(job)
        } finally {
            synchronized(this) { active.remove(job) }
            try { job.release() } finally { job.destroy() }
        }
    }

    /** Returns the local v2 report JSON. Never log this value. */
    override suspend fun evaluate(text: String): String = managed(text) { it.packReport() }

    /** Returns a typed local v2 report. Never log this value. */
    override suspend fun evaluateReport(text: String): PackReport =
        PackReport.fromJson(evaluate(text))

    /** Atomically returns the typed v2 report and redacted copy strictly for `complete/redact`. */
    override suspend fun redact(text: String): PackRedactionOutcome {
        val raw = managed(text) { it.packRedaction() }
        val report = PackReport.fromJson(raw.reportJson)
        val validArtifact = (raw.redactedText != null) == (report.status == "complete" && report.action == "redact")
        if (!validArtifact) throw GuardException.InvalidReference()
        return PackRedactionOutcome(report, raw.redactedText)
    }

    /**
     * Pass only the immutable checked value. Releases the native evaluation handle before
     * invoking [onReady]. Exceptions always hold the handoff.
     */
    override suspend fun submit(text: String, onReady: suspend (String) -> Unit): Boolean {
        val accepted = managed(text) { it.canSubmit() }
        currentCoroutineContext().ensureActive()
        synchronized(this) {
            if (closed || !accepted || engine.diagnostics().closing) return false
        }
        onReady(text)
        return true
    }

    /** Check independent values with this plan. Field names are trusted app metadata.
     * The callback receives only the read-only snapshot, after all jobs are released.
     */
    suspend fun submitFields(
        values: Map<String, String>,
        expectedFields: Set<String>? = null,
        onReady: suspend (Map<String, String>) -> Unit,
    ): Boolean {
        val limit = synchronized(this) {
            if (closed) throw GuardException.Closed()
            engine.maxInputBytes().toInt()
        }
        if (values.size !in 1..512) throw GuardException.ResourceLimit("fieldCountQuota")
        val captured = LinkedHashMap<String, String>()
        var remaining = 1_048_576
        for ((name, text) in values) {
            if (captured.size >= 512 || name in captured) throw GuardException.ResourceLimit("fieldCountQuota")
            if (name.isEmpty() || name.length > 128 || checkedUtf8Size(name, 512) > 128) {
                throw GuardException.ResourceLimit("fieldNameQuota")
            }
            remaining -= checkedUtf8Size(text, limit)
            if (remaining < 0) throw GuardException.ResourceLimit("batchBytesQuota")
            captured[name] = text
        }
        if (captured.isEmpty() || captured.size != values.size) return false
        if (expectedFields != null && captured.keys != expectedFields) return false
        for (text in captured.values) {
            if (!managed(text) { it.canSubmit() }) return false
        }
        currentCoroutineContext().ensureActive()
        synchronized(this) {
            if (closed || engine.diagnostics().closing) return false
        }
        onReady(java.util.Collections.unmodifiableMap(captured))
        return true
    }

    /** Value-returning variant of [submit]. */
    override suspend fun <T> submitReturning(text: String, onReady: suspend (String) -> T): T? {
        val accepted = managed(text) { it.canSubmit() }
        currentCoroutineContext().ensureActive()
        synchronized(this) {
            if (closed || !accepted || engine.diagnostics().closing) return null
        }
        return onReady(text)
    }

    @Synchronized
    override fun close() {
        if (!closed) {
            closed = true
            try { active.toList().forEach { it.cancel() } } finally { policy.destroy() }
        }
    }
}

/** Compiles an exact list of locally registered versioned pack IDs. */
fun GuardEngine.textSession(vararg packs: String): GuardTextSession {
    if (packs.size !in 1..128 || packs.any { it.length > 128 || !it.matches(Regex("[a-zA-Z0-9._@-]+")) }) {
        throw GuardException.InvalidPolicy("policyPackCountQuota")
    }
    val refs = packs.joinToString(",") { "\"" + it + "\"" }
    return textSessionFromJson("""{"schemaVersion":2,"id":"session","version":"1","packs":[$refs]}""")
}

fun GuardEngine.textSessionFromJson(document: String): GuardTextSession =
    GuardTextSession(this, compilePlan(document))
