package io.github.dhruv1110.ondevice_guard

import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.github.dhruv1110.ondeviceguard.*
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

class OndeviceGuardPlugin : FlutterPlugin {
    private var bridge: GuardBridge? = null
    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        bridge = GuardBridge(); GuardHostApi.setUp(binding.binaryMessenger, bridge)
    }
    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        GuardHostApi.setUp(binding.binaryMessenger, null)
        bridge?.detach(); bridge = null
    }
}
private class Session(val engine: GuardEngine, val maxInputBytes: Int) {
    val mutex=Mutex(); var closing=false
    val snapshots=mutableMapOf<String,TextSnapshot>()
    val policies=mutableMapOf<String,ValidatedPolicy>()
    val jobs=mutableMapOf<String,EvaluationHandle>()
}
private class GuardBridge : GuardHostApi {
    private val mutex=Mutex()
    private val sessions=ConcurrentHashMap<String,Session>()
    private var detached=false
    private fun error(code:String):Nothing = throw FlutterError(code,null,null)
    private suspend fun <T> safe(block:suspend ()->T):T = withContext(Dispatchers.Default) {
        try { block() } catch(e: FlutterError) { throw e }
        catch(e: GuardException) { throw FlutterError(e.javaClass.simpleName,null,null) }
        catch(e: Throwable) { throw FlutterError("InternalFailure",null,null) }
    }
    private suspend fun <T> access(id:String,block:(Session)->T):T {
        val s=sessions[id] ?: error("Closed")
        return s.mutex.withLock { if(s.closing) error("Closed"); block(s) }
    }
    override suspend fun createEngine(limits:GuardLimits?):GuardCreated = safe { mutex.withLock {
        if(detached) error("Closed"); if(!android.os.Process.is64Bit()) error("UnsupportedCapability"); if(sessions.size>=4) error("ResourceLimit")
        fun checked(n:Long):UInt { if(n<0 || n>UInt.MAX_VALUE.toLong()) error("InvalidConfiguration");return n.toUInt() }
        val options=limits?.let{Limits(checked(it.maxInputBytes),checked(it.maxNormalizedBytes),checked(it.maxFindings),checked(it.maxSnapshots),checked(it.maxRetainedBytes),checked(it.maxQueuedJobs),checked(it.deadlineMs))}
        val e=GuardEngine(options);val id=UUID.randomUUID().toString();sessions[id]=Session(e,(options?.maxInputBytes ?: 262144u).toInt())
        GuardCreated(id,capabilities(e.capabilities()))
    } }
    override suspend fun validatePolicy(engineId:String,policy:GuardPolicy):String = safe { access(engineId) { s ->
        if(s.policies.size>=64) error("ResourceLimit")
        if(policy.rules.isEmpty() || policy.rules.size>64) error("InvalidPolicy")
        val p=Policy(policy.id,policy.version,policy.rules.map{Rule(it.id,Detector.entries[it.detector.ordinal],it.required,Action.entries[it.onMatch.ordinal],Unavailable.entries[it.onUnavailable.ordinal],it.pattern,it.allowlist)})
        val id=UUID.randomUUID().toString();s.policies[id]=s.engine.validatePolicy(p);id
    } }
    override suspend fun captureText(engineId:String,utf16:List<Long>):String = safe { access(engineId) { s ->
        if(utf16.size>s.maxInputBytes) error("InputTooLarge")
        val data=utf16.map { if(it<0 || it>65535) error("InvalidEncoding");it.toUShort() }
        val snapshot=s.engine.captureUtf16(data);val id=snapshot.id();s.snapshots[id]=snapshot;id
    } }
    override suspend fun startText(engineId:String,snapshotId:String,policyId:String):String = safe { access(engineId) { s ->
        if(s.jobs.size>=64) error("ResourceLimit")
        val j=s.engine.startText(s.snapshots[snapshotId] ?: error("InvalidReference"),s.policies[policyId] ?: error("InvalidReference"));val id=j.id();s.jobs[id]=j;id
    } }
    override suspend fun result(engineId:String,jobId:String):GuardResult = safe {
        val j=access(engineId) {it.jobs[jobId] ?: error("ReleasedReference")};result(j.result())
    }
    override suspend fun cancel(engineId:String,jobId:String):GuardCancelAck = safe { access(engineId) { GuardCancelAck.entries[(it.jobs[jobId] ?: error("ReleasedReference")).cancel().ordinal] } }
    override suspend fun readRedactedText(engineId:String,jobId:String):String = safe { access(engineId) {(it.jobs[jobId] ?: error("ReleasedReference")).readRedactedText()} }
    override suspend fun releaseSnapshot(engineId:String,snapshotId:String) { safe { access(engineId) {it.snapshots.remove(snapshotId)?.let{v->v.release();v.destroy()}} } }
    override suspend fun releasePolicy(engineId:String,policyId:String) { safe { access(engineId) {it.policies.remove(policyId)?.destroy()} } }
    override suspend fun releaseJob(engineId:String,jobId:String) { safe { access(engineId) {it.jobs.remove(jobId)?.let{v->v.release();v.destroy()}} } }
    override suspend fun diagnostics(engineId:String):GuardDiagnostics = safe { access(engineId) { val d=it.engine.diagnostics();GuardDiagnostics(d.schemaVersion.toLong(),d.coreVersion,d.profile,d.completedEvaluations.toLong(),d.totalExecutionMicros.toLong(),d.retainedInputBytes.toLong(),d.retainedSnapshots.toLong(),d.closing)} }
    override suspend fun close(engineId:String) { safe {
        val s=sessions[engineId] ?: return@safe
        s.mutex.withLock {s.closing=true}
        s.engine.shutdown()
        s.mutex.withLock {
            s.snapshots.values.forEach{it.release();it.destroy()};s.policies.values.forEach{it.destroy()}
            s.jobs.clear();s.snapshots.clear();s.policies.clear()
        }
        sessions.remove(engineId,s)
        // Native object cleanup follows coroutine completion, avoiding racing destroy calls.
    } }
    fun detach() { CoroutineScope(Dispatchers.Default).launch {mutex.withLock {detached=true};sessions.keys.toList().forEach{close(it)} } }
    private fun capabilities(c:Capabilities)=GuardCapabilities(c.schemaVersion.toLong(),c.coreVersion,c.profile,c.detectors.map{GuardDetector.entries[it.ordinal]},c.ibanCountries,c.models,c.ocr,c.images,c.streaming)
    private fun result(r:EvaluationResult)=GuardResult(r.evaluationId,r.snapshotId,r.policyId,r.policyVersion,GuardStatus.entries[r.status.ordinal],GuardAction.entries[r.action.ordinal],
        r.findings.map{GuardFinding(it.startUtf8.toLong(),it.endUtf8.toLong(),it.startUtf16.toLong(),it.endUtf16.toLong(),GuardDetector.entries[it.detector.ordinal],it.ruleId,it.category,it.evidence)},
        r.coverage.map{GuardCoverage(it.ruleId,GuardDetector.entries[it.detector.ordinal],it.required,GuardCoverageState.entries[it.state.ordinal],it.processedUtf8Bytes.toLong(),it.reason)},r.warnings,r.elapsedMicros.toLong())
}
