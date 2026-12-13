package io.github.dhruv1110.ondeviceguard

import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive

/** Transport preflight only. Rust remains authoritative for validation and detection. */
fun GuardEngine.captureText(text: String): TextSnapshot {
    val limit = maxInputBytes().toInt()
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
    return captureUtf16(text.map { it.code.toUShort() })
}

/** Reuse a compiled plan. Close the session before shutting down its engine. */
class GuardTextSession internal constructor(
    private val engine: GuardEngine,
    private val policy: ValidatedPolicy,
) : AutoCloseable {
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
    suspend fun evaluate(text: String): String = managed(text) { it.packReport() }

    /** Pass only the immutable checked value. Exceptions always hold the handoff. */
    suspend fun submit(text: String, onReady: (String) -> Unit): Boolean {
        val accepted = managed(text) { it.canSubmit() }
        currentCoroutineContext().ensureActive()
        synchronized(this) {
            if (closed || !accepted || engine.diagnostics().closing) return false
        }
        onReady(text)
        return true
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
        throw GuardException.InvalidPolicy()
    }
    val refs = packs.joinToString(",") { "\"" + it + "\"" }
    return textSessionFromJson("""{"schemaVersion":2,"id":"session","version":"1","packs":[$refs]}""")
}

fun GuardEngine.textSessionFromJson(document: String): GuardTextSession =
    GuardTextSession(this, compilePlan(document))
