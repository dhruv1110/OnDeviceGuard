package io.github.dhruv1110.ondevice_guard

import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.github.dhruv1110.ondevice_guard.lifecycle.OwnedEvaluation
import io.github.dhruv1110.ondeviceguard.GuardWorkflow
import io.github.dhruv1110.ondeviceguard.GuardEngine
import io.github.dhruv1110.ondeviceguard.GuardException
import io.github.dhruv1110.ondeviceguard.Limits
import io.github.dhruv1110.ondeviceguard.OnDeviceGuardDeveloperNotice
import io.github.dhruv1110.ondeviceguard.StreamSession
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

// All fields are accessed under the owning session mutex. A suspended
// reader keeps the wrapper alive across release or engine teardown.
private class WorkflowLease(val handle: GuardWorkflow) {
    var active = false
    var released = false
    fun release() {
        released = true
        try { handle.release() } finally { if (!active) handle.destroy() }
    }
}

private class Session(val engine: GuardEngine) {
    val maxInputBytes = engine.maxInputBytes().toInt()
    val mutex = Mutex()
    val snapshots = mutableMapOf<String, TextSnapshot>()
    val policies = mutableMapOf<String, ValidatedPolicy>()
    val jobs = mutableMapOf<String, OwnedEvaluation>()
    val workflows = mutableMapOf<String, WorkflowLease>()
    val streams = mutableMapOf<String, StreamSession>()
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

    private fun error(code: String, reason: String? = null): Nothing =
        throw FlutterError(code, null, reason)

    private fun GuardException.toFlutterError(): FlutterError = when (this) {
        is GuardException.InvalidConfiguration -> FlutterError("InvalidConfiguration", null, reason)
        is GuardException.InvalidPolicy -> FlutterError("InvalidPolicy", null, reason)
        is GuardException.InvalidRegex -> FlutterError("InvalidRegex", null, reason)
        is GuardException.UnsupportedCapability -> FlutterError("UnsupportedCapability", null, reason)
        is GuardException.InvalidEncoding -> FlutterError("InvalidEncoding", null, null)
        is GuardException.InputTooLarge -> FlutterError("InputTooLarge", null, null)
        is GuardException.ResourceLimit -> FlutterError("ResourceLimit", null, reason)
        is GuardException.Busy -> FlutterError("Busy", null, null)
        is GuardException.Closed -> FlutterError("Closed", null, null)
        is GuardException.InvalidReference -> FlutterError("InvalidReference", null, null)
        is GuardException.ReleasedReference -> FlutterError("ReleasedReference", null, null)
        is GuardException.ArtifactUnavailable -> FlutterError("ArtifactUnavailable", null, null)
        is GuardException.InternalFailure -> FlutterError("InternalFailure", null, null)
    }

    private suspend fun <T> safe(block: suspend () -> T): T = withContext(Dispatchers.Default) {
        try {
            block()
        } catch (exception: CancellationException) {
            throw exception
        } catch (exception: FlutterError) {
            throw exception
        } catch (exception: GuardException) {
            throw exception.toFlutterError()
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

    override suspend fun openWorkflow(engineId: String, policyId: String, candidateId: String?, ttlSeconds: Long): String = safe {
        access(engineId) { s ->
            if (s.workflows.size >= 8) error("ResourceLimit")
            if (ttlSeconds !in 1L..3600L) error("InvalidConfiguration")
            val policy = s.policies[policyId] ?: error("InvalidReference")
            val candidate = candidateId?.let { s.policies[it] ?: error("InvalidReference") }
            val id = UUID.randomUUID().toString()
            s.workflows[id] = WorkflowLease(s.engine.openWorkflow(policy, candidate, ttlSeconds.toUInt()))
            id
        }
    }

    override suspend fun runWorkflow(engineId: String, workflowId: String, operation: String, inputs: List<String>): String = safe {
        val (owner, lease) = access(engineId) { s ->
            val entry = s.workflows[workflowId] ?: error("ReleasedReference")
            if (entry.active) error("Busy")
            if (inputs.size !in 1..512 || inputs.sumOf { it.length.toLong() } > s.maxInputBytes) error("ResourceLimit")
            if (operation != "compare" && inputs.size != 1) error("InvalidConfiguration")
            entry.active = true
            s to entry
        }
        try {
            val output = when (operation) {
                "json" -> lease.handle.protectJson(inputs.single())
                "alias" -> lease.handle.pseudonymize(inputs.single())
                "restore" -> lease.handle.restoreLocal(inputs.single())
                "compare" -> lease.handle.compare(inputs)
                else -> error("InvalidConfiguration")
            }
            owner.mutex.withLock {
                if (lease.released || owner.closing != null) error("Closed")
                output
            }
        } finally {
            withContext(NonCancellable) {
                owner.mutex.withLock {
                    lease.active = false
                    if (lease.released) lease.handle.destroy()
                }
            }
        }
    }

    override suspend fun releaseWorkflow(engineId: String, workflowId: String) {
        safe { access(engineId) { it.workflows.remove(workflowId)?.release() } }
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
            val limit = session.maxInputBytes
            if (utf16.size > limit) error("InputTooLarge")
            var bytes = 0
            var index = 0
            while (index < utf16.size) {
                val unit = utf16[index]
                if (unit < 0 || unit > 65535) error("InvalidEncoding")
                val u = unit.toInt()
                bytes += when {
                    u < 0x80 -> 1
                    u < 0x800 -> 2
                    u in 0xd800..0xdbff -> {
                        if (index + 1 >= utf16.size) error("InvalidEncoding")
                        val low = utf16[index + 1]
                        if (low < 0xdc00 || low > 0xdfff) error("InvalidEncoding")
                        index += 1
                        4
                    }
                    u in 0xdc00..0xdfff -> error("InvalidEncoding")
                    else -> 3
                }
                if (bytes > limit) error("InputTooLarge")
                index += 1
            }
            val out = ByteArray(bytes)
            var outPos = 0
            index = 0
            while (index < utf16.size) {
                val u = utf16[index].toInt()
                when {
                    u < 0x80 -> out[outPos++] = u.toByte()
                    u < 0x800 -> {
                        out[outPos++] = (0xC0 or (u shr 6)).toByte()
                        out[outPos++] = (0x80 or (u and 0x3F)).toByte()
                    }
                    u in 0xd800..0xdbff -> {
                        val low = utf16[++index].toInt()
                        val cp = 0x10000 + (((u - 0xD800) shl 10) or (low - 0xDC00))
                        out[outPos++] = (0xF0 or (cp shr 18)).toByte()
                        out[outPos++] = (0x80 or ((cp shr 12) and 0x3F)).toByte()
                        out[outPos++] = (0x80 or ((cp shr 6) and 0x3F)).toByte()
                        out[outPos++] = (0x80 or (cp and 0x3F)).toByte()
                    }
                    else -> {
                        out[outPos++] = (0xE0 or (u shr 12)).toByte()
                        out[outPos++] = (0x80 or ((u shr 6) and 0x3F)).toByte()
                        out[outPos++] = (0x80 or (u and 0x3F)).toByte()
                    }
                }
                index += 1
            }
            val snapshot = session.engine.captureUtf8(out)
            val id = snapshot.id()
            session.snapshots[id] = snapshot
            id
        }
    }

    override suspend fun startText(engineId: String, snapshotId: String, policyId: String, preview: Boolean): String = safe {
        access(engineId) { session ->
            if (session.jobs.size >= 64) error("ResourceLimit")
            val snapshot = session.snapshots[snapshotId] ?: error("InvalidReference")
            val policy = session.policies[policyId] ?: error("InvalidReference")
            val job = if (preview) session.engine.startPreview(snapshot, policy)
                else session.engine.startText(snapshot, policy)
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
                    session.mutex.withLock {
                        session.workflows.values.forEach { workflow -> cleanup { workflow.release() } }
                        session.workflows.clear()
                        session.streams.values.forEach { stream ->
                            cleanup { stream.cancel() }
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
                        session.streams.values.forEach { stream ->
                            cleanup { stream.release() }
                            cleanup { stream.destroy() }
                        }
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
                        session.streams.clear()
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

    override suspend fun startStream(
        engineId: String,
        policyId: String,
        config: GuardStreamConfig?,
    ): String = safe {
        access(engineId) { session ->
            if (session.streams.size >= 8) error("ResourceLimit")
            val policy = session.policies[policyId] ?: error("InvalidReference")
            val stream = session.engine.startStream(policy, config?.toNative())
            val id = stream.id()
            session.streams[id] = stream
            id
        }
    }

    override suspend fun pushStreamUtf8(
        engineId: String,
        streamId: String,
        bytes: ByteArray,
    ): GuardStreamStep = safe {
        access(engineId) { session ->
            val stream = session.streams[streamId] ?: error("ReleasedReference")
            stream.pushUtf8(bytes).toFlutter()
        }
    }

    override suspend fun finishStream(engineId: String, streamId: String): GuardStreamFinal = safe {
        access(engineId) { session ->
            val stream = session.streams[streamId] ?: error("ReleasedReference")
            stream.finish().toFlutter()
        }
    }

    override suspend fun cancelStream(engineId: String, streamId: String): GuardCancelAck = safe {
        access(engineId) { session ->
            val stream = session.streams[streamId] ?: error("ReleasedReference")
            stream.cancel().toFlutter()
        }
    }

    override suspend fun releaseStream(engineId: String, streamId: String) {
        safe {
            access(engineId) { session ->
                session.streams.remove(streamId)?.let { stream ->
                    try {
                        stream.release()
                    } finally {
                        stream.destroy()
                    }
                }
            }
        }
    }

    override suspend fun setMaxPendingEscalations(engineId: String, maxPending: Long) {
        safe {
            if (maxPending < 0 || maxPending > UInt.MAX_VALUE.toLong()) {
                error("InvalidConfiguration")
            }
            access(engineId) { session ->
                session.engine.setMaxPendingEscalations(maxPending.toUInt())
            }
        }
    }

    override suspend fun awaitEscalation(
        engineId: String,
        jobId: String,
        adapterProfile: GuardAdapterProfile,
    ): GuardEscalationRequest? = safe {
        val lease = access(engineId) { session ->
            session.jobs[jobId]?.acquireResult() ?: error("ReleasedReference")
        }
        try {
            lease.awaitEscalation(adapterProfile.toNative())?.toFlutter()
        } finally {
            lease.close()
        }
    }

    override suspend fun submitEscalationVerdictJson(
        engineId: String,
        jobId: String,
        verdictJson: String,
    ): GuardSubmitAck = safe {
        access(engineId) { session ->
            val job = session.jobs[jobId] ?: error("ReleasedReference")
            job.handle.submitEscalationVerdictJson(verdictJson).toFlutter()
        }
    }

    override suspend fun failEscalation(
        engineId: String,
        jobId: String,
        requestNonce: String,
        reason: GuardAdapterFailureReason,
    ): GuardSubmitAck = safe {
        access(engineId) { session ->
            val job = session.jobs[jobId] ?: error("ReleasedReference")
            job.handle.failEscalation(requestNonce, reason.toNative()).toFlutter()
        }
    }

    override suspend fun exportImpactMetrics(engineId: String): String = safe {
        access(engineId) { it.engine.exportImpactMetrics() }
    }

    override suspend fun exportDiagnosticsBundle(engineId: String): String = safe {
        access(engineId) { it.engine.exportDiagnosticsBundle() }
    }

    override suspend fun normalizeLexiconTerm(term: String, foldObfuscation: Boolean): String = safe {
        io.github.dhruv1110.ondeviceguard.normalizeLexiconTerm(term, foldObfuscation)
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
