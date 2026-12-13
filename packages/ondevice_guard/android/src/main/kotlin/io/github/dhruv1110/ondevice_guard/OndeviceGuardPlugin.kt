package io.github.dhruv1110.ondevice_guard

import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.github.dhruv1110.ondevice_guard.lifecycle.OwnedEvaluation
import io.github.dhruv1110.ondeviceguard.GuardEngine
import io.github.dhruv1110.ondeviceguard.GuardException
import io.github.dhruv1110.ondeviceguard.Limits
import io.github.dhruv1110.ondeviceguard.OnDeviceGuardDeveloperNotice
import io.github.dhruv1110.ondeviceguard.TextSnapshot
import io.github.dhruv1110.ondeviceguard.ValidatedPolicy
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

class OndeviceGuardPlugin : FlutterPlugin {
    private var bridge: GuardBridge? = null

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        bridge = GuardBridge()
        GuardHostApi.setUp(binding.binaryMessenger, bridge)
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        GuardHostApi.setUp(binding.binaryMessenger, null)
        bridge?.detach()
        bridge = null
    }
}

private class Session(val engine: GuardEngine) {
    val maxInputBytes = engine.maxInputBytes().toInt()
    val mutex = Mutex()
    val snapshots = mutableMapOf<String, TextSnapshot>()
    val policies = mutableMapOf<String, ValidatedPolicy>()
    val jobs = mutableMapOf<String, OwnedEvaluation>()
    var closing: CompletableDeferred<Unit>? = null
}

/** Owns transport references only; validation, decisions and worker shutdown stay in Rust. */
internal class GuardBridge(
    private val engineFactory: (Limits?) -> GuardEngine = { GuardEngine(it, showDeveloperNotice = false) },
    private val supports64Bit: () -> Boolean = { android.os.Process.is64Bit() },
) : GuardHostApi {
    private val mutex = Mutex()
    private val sessions = ConcurrentHashMap<String, Session>()
    // Every attachment gets a fresh bridge and scope. Detach drains it before cancellation.
    private val detachScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val detachMonitor = Any()
    private var detachTask: Job? = null
    private var detached = false

    private fun error(code: String): Nothing = throw FlutterError(code, null, null)

    private suspend fun <T> safe(block: suspend () -> T): T = withContext(Dispatchers.Default) {
        try {
            block()
        } catch (exception: CancellationException) {
            throw exception
        } catch (exception: FlutterError) {
            throw exception
        } catch (exception: GuardException) {
            throw FlutterError(exception.javaClass.simpleName, null, null)
        } catch (exception: Throwable) {
            throw FlutterError("InternalFailure", null, null)
        }
    }

    private suspend fun <T> access(id: String, block: (Session) -> T): T {
        val session = sessions[id] ?: error("Closed")
        return session.mutex.withLock {
            if (session.closing != null) error("Closed")
            block(session)
        }
    }

    override suspend fun createEngine(limits: GuardLimits?, debugMode: Boolean): GuardCreated = safe {
        mutex.withLock {
            if (detached) error("Closed")
            if (!supports64Bit()) error("UnsupportedCapability")
            if (sessions.size >= 4) error("ResourceLimit")
            val engine = engineFactory(limits?.toNative())
            try {
                val session = Session(engine)
                val id = UUID.randomUUID().toString()
                val created = GuardCreated(id, engine.capabilities().toFlutter())
                sessions[id] = session
                OnDeviceGuardDeveloperNotice.showIfDebug(debugMode)
                created
            } catch (exception: Throwable) {
                withContext(NonCancellable) {
                    try {
                        engine.shutdown()
                    } catch (cleanupFailure: Throwable) {
                        exception.addSuppressed(cleanupFailure)
                    } finally {
                        try {
                            engine.destroy()
                        } catch (cleanupFailure: Throwable) {
                            exception.addSuppressed(cleanupFailure)
                        }
                    }
                }
                throw exception
            }
        }
    }

    override suspend fun validatePolicy(engineId: String, policy: GuardPolicy): String = safe {
        access(engineId) { session ->
            if (session.policies.size >= 64) error("ResourceLimit")
            if (policy.rules.isEmpty() || policy.rules.size > 64) error("InvalidPolicy")
            val validated = session.engine.validatePolicy(policy.toNative())
            val id = UUID.randomUUID().toString()
            session.policies[id] = validated
            id
        }
    }

    override suspend fun compilePlan(engineId: String, document: String): String = safe {
        access(engineId) { session ->
            if (session.policies.size >= 64 || document.length > 524288) error("ResourceLimit")
            val id = UUID.randomUUID().toString()
            session.policies[id] = session.engine.compilePlan(document)
            id
        }
    }

    override suspend fun describePlan(engineId: String, policyId: String): String = safe {
        access(engineId) { it.policies[policyId]?.describePlan() ?: error("InvalidReference") }
    }

    override suspend fun packCatalog(engineId: String): String = safe {
        access(engineId) { it.engine.packCatalog() }
    }

    override suspend fun packReport(engineId: String, jobId: String): String = safe {
        val lease = access(engineId) {
            it.jobs[jobId]?.acquireResult() ?: error("ReleasedReference")
        }
        try {
            lease.packReport()
        } finally {
            lease.close()
        }
    }

    override suspend fun captureText(engineId: String, utf16: List<Long>): String = safe {
        access(engineId) { session ->
            if (utf16.size > session.maxInputBytes) error("InputTooLarge")
            val units = utf16.map { unit ->
                if (unit < 0 || unit > 65535) error("InvalidEncoding")
                unit.toUShort()
            }
            val snapshot = session.engine.captureUtf16(units)
            val id = snapshot.id()
            session.snapshots[id] = snapshot
            id
        }
    }

    override suspend fun startText(engineId: String, snapshotId: String, policyId: String): String = safe {
        access(engineId) { session ->
            if (session.jobs.size >= 64) error("ResourceLimit")
            val snapshot = session.snapshots[snapshotId] ?: error("InvalidReference")
            val policy = session.policies[policyId] ?: error("InvalidReference")
            val job = session.engine.startText(snapshot, policy)
            val id = job.id()
            session.jobs[id] = OwnedEvaluation(job)
            id
        }
    }

    override suspend fun result(engineId: String, jobId: String): GuardResult = safe {
        // The lease covers the handoff to generated result(), not only its suspended wait.
        val lease = access(engineId) { session ->
            session.jobs[jobId]?.acquireResult() ?: error("ReleasedReference")
        }
        try {
            lease.result().toFlutter()
        } finally {
            lease.close()
        }
    }

    override suspend fun cancel(engineId: String, jobId: String): GuardCancelAck = safe {
        access(engineId) { session ->
            val job = session.jobs[jobId] ?: error("ReleasedReference")
            job.handle.cancel().toFlutter()
        }
    }

    override suspend fun readRedactedText(engineId: String, jobId: String): String = safe {
        access(engineId) { session ->
            val job = session.jobs[jobId] ?: error("ReleasedReference")
            job.handle.readRedactedText()
        }
    }

    override suspend fun releaseSnapshot(engineId: String, snapshotId: String) {
        safe {
            access(engineId) { session ->
                session.snapshots.remove(snapshotId)?.let { snapshot ->
                    snapshot.release()
                    snapshot.destroy()
                }
            }
        }
    }

    override suspend fun releasePolicy(engineId: String, policyId: String) {
        safe { access(engineId) { it.policies.remove(policyId)?.destroy() } }
    }

    override suspend fun releaseJob(engineId: String, jobId: String) {
        safe { access(engineId) { it.jobs.remove(jobId)?.release() } }
    }

    override suspend fun diagnostics(engineId: String): GuardDiagnostics = safe {
        access(engineId) { it.engine.diagnostics().toFlutter() }
    }

    override suspend fun close(engineId: String) {
        safe {
            // Once admission closes, caller cancellation must not strand the owning teardown.
            withContext(NonCancellable) {
                val session = sessions[engineId] ?: return@withContext
                var ownsClose = false
                val completed = session.mutex.withLock {
                    session.closing ?: CompletableDeferred<Unit>().also {
                        session.closing = it
                        ownsClose = true
                    }
                }
                if (!ownsClose) {
                    completed.await()
                    return@withContext
                }
                try {
                    var failure: Throwable? = null
                    fun cleanup(operation: () -> Unit) {
                        try {
                            operation()
                        } catch (exception: Throwable) {
                            if (failure == null) failure = exception else failure!!.addSuppressed(exception)
                        }
                    }
                    var shutdownCompleted = false
                    try {
                        session.engine.shutdown()
                        shutdownCompleted = true
                    } catch (exception: Throwable) {
                        failure = exception
                    }
                    session.mutex.withLock {
                        session.snapshots.values.forEach { snapshot ->
                            cleanup { snapshot.release() }
                            cleanup { snapshot.destroy() }
                        }
                        session.policies.values.forEach { policy -> cleanup { policy.destroy() } }
                        session.jobs.values.forEach { job ->
                            cleanup {
                                if (shutdownCompleted) job.disposeAfterShutdown() else job.release()
                            }
                        }
                        session.snapshots.clear()
                        session.policies.clear()
                        session.jobs.clear()
                    }
                    cleanup { session.engine.destroy() }
                    failure?.let { throw it }
                    completed.complete(Unit)
                } catch (exception: Throwable) {
                    completed.completeExceptionally(exception)
                    throw exception
                } finally {
                    sessions.remove(engineId, session)
                }
            }
        }
    }

    fun detach(): Job = synchronized(detachMonitor) {
        detachTask ?: detachScope.launch {
            try {
                mutex.withLock { detached = true }
                // Includes sessions already closing; close joins their owning teardown.
                sessions.keys.toList().forEach { id ->
                    try {
                        close(id)
                    } catch (_: FlutterError) {
                        // One failed teardown must not prevent draining the other sessions.
                    }
                }
            } finally {
                detachScope.cancel()
            }
        }.also { detachTask = it }
    }
}
