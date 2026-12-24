package io.github.dhruv1110.ondevice_guard.lifecycle

import io.github.dhruv1110.ondeviceguard.AdapterProfile
import io.github.dhruv1110.ondeviceguard.EscalationRequest
import io.github.dhruv1110.ondeviceguard.EvaluationHandle
import io.github.dhruv1110.ondeviceguard.EvaluationResult
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Keeps a native wrapper alive across the bridge's unlocked, suspending result call.
 *
 * Acquire a lease while holding session admission. Explicit release invalidates the Rust job
 * immediately; destruction waits for every admitted result reader. After worker shutdown,
 * disposal also waits for those readers before releasing their terminal metadata.
 */
internal class OwnedEvaluation(val handle: EvaluationHandle) {
    private val monitor = Any()
    private var readers = 0
    private var disposalRequested = false
    private var released = false
    private var destroyed = false

    fun acquireResult(): ResultLease? = synchronized(monitor) {
        if (disposalRequested) return@synchronized null
        readers += 1
        ResultLease(this)
    }

    fun release() = synchronized(monitor) {
        disposalRequested = true
        try {
            releaseNative()
        } finally {
            destroyIfUnused()
        }
    }

    fun disposeAfterShutdown() = synchronized(monitor) {
        disposalRequested = true
        destroyIfUnused()
    }

    private fun releaseNative() {
        if (!released) {
            released = true
            handle.release()
        }
    }

    private fun destroyIfUnused() {
        if (disposalRequested && readers == 0 && !destroyed) {
            try {
                releaseNative()
            } finally {
                destroyed = true
                handle.destroy()
            }
        }
    }

    private fun finishResult() = synchronized(monitor) {
        check(readers > 0)
        readers -= 1
        destroyIfUnused()
    }

    internal class ResultLease(private val owner: OwnedEvaluation) : AutoCloseable {
        private val closed = AtomicBoolean(false)

        suspend fun packReport(): String = owner.handle.packReport()

        suspend fun result(): EvaluationResult = owner.handle.result()

        suspend fun awaitEscalation(adapterProfile: AdapterProfile): EscalationRequest? =
            owner.handle.awaitEscalation(adapterProfile)

        override fun close() {
            if (closed.compareAndSet(false, true)) owner.finishResult()
        }
    }
}
