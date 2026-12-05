import Flutter
import Foundation

public final class OndeviceGuardPlugin: NSObject, FlutterPlugin {
    private let bridge = GuardBridge()
    public static func register(with registrar: FlutterPluginRegistrar) {
        let plugin = OndeviceGuardPlugin()
        GuardHostApiSetup.setUp(binaryMessenger: registrar.messenger(), api: plugin.bridge)
        registrar.publish(plugin)
    }
    public func detachFromEngine(for registrar: FlutterPluginRegistrar) {
        GuardHostApiSetup.setUp(binaryMessenger: registrar.messenger(), api: nil)
        Task { await bridge.detach() }
    }
}
private final class Session {
    let engine: GuardEngine
    let maxInputBytes: Int
    var snapshots: [String: TextSnapshot] = [:]
    var policies: [String: ValidatedPolicy] = [:]
    var jobs: [String: EvaluationHandle] = [:]
    var closing = false
    init(_ engine: GuardEngine, maxInputBytes: Int) { self.engine = engine; self.maxInputBytes = maxInputBytes }
}
private actor GuardBridge: GuardHostApi {
    private var sessions: [String: Session] = [:]
    private var detached = false
    private let detectors: [Detector] = [.paymentCard, .iban, .usSsn, .githubPat, .privateKey, .customRegex]
    private let actions: [Action] = [.allow, .warn, .redact, .needsReview, .block]
    private let unavailable: [Unavailable] = [.recordWarning, .needsReview, .block]
    private let states: [CoverageState] = [.completed, .skipped, .limitExceeded, .failed, .canceled]
    private let statuses: [Status] = [.complete, .incomplete, .canceled, .failed]
    private func failure(_ code: String) -> PigeonError { PigeonError(code: code, message: nil, details: nil) }
    private func safe<T>(_ operation: () throws -> T) throws -> T {
        do { return try operation() }
        catch let error as PigeonError { throw error }
        catch let error as GuardError { throw failure(String(describing: error)) }
        catch { throw failure("InternalFailure") }
    }
    private func session(_ id: String) throws -> Session {
        guard let value = sessions[id], !value.closing else { throw failure("Closed") }
        return value
    }
    private func u32(_ value: Int64) throws -> UInt32 {
        guard let n = UInt32(exactly: value) else { throw failure("InvalidConfiguration") }; return n
    }
    func createEngine(limits: GuardLimits?) async throws -> GuardCreated {
        try safe {
            guard !detached else { throw failure("Closed") }
            guard sessions.count < 4 else { throw failure("ResourceLimit") }
            let options = try limits.map { try Limits(maxInputBytes: u32($0.maxInputBytes), maxNormalizedBytes: u32($0.maxNormalizedBytes), maxFindings: u32($0.maxFindings), maxSnapshots: u32($0.maxSnapshots), maxRetainedBytes: u32($0.maxRetainedBytes), maxQueuedJobs: u32($0.maxQueuedJobs), deadlineMs: u32($0.deadlineMs)) }
            let engine = try GuardEngine(limits: options); let id = UUID().uuidString
            sessions[id] = Session(engine, maxInputBytes: Int(options?.maxInputBytes ?? 262144)); let c = engine.capabilities()
            return GuardCreated(engineId: id, capabilities: GuardCapabilities(schemaVersion: Int64(c.schemaVersion), coreVersion: c.coreVersion, profile: c.profile, detectors: c.detectors.map { GuardDetector(rawValue: detectors.firstIndex(of: $0)!)! }, ibanCountries: c.ibanCountries, models: c.models, ocr: c.ocr, images: c.images, streaming: c.streaming))
        }
    }
    func validatePolicy(engineId: String, policy: GuardPolicy) async throws -> String {
        try safe {
            let s = try session(engineId); guard s.policies.count < 64 else { throw failure("ResourceLimit") }
            guard !policy.rules.isEmpty && policy.rules.count <= 64 else { throw failure("InvalidPolicy") }
            let p = Policy(id: policy.id, version: policy.version, rules: policy.rules.map { Rule(id: $0.id, detector: detectors[$0.detector.rawValue], required: $0.required, onMatch: actions[$0.onMatch.rawValue], onUnavailable: unavailable[$0.onUnavailable.rawValue], pattern: $0.pattern, allowlist: $0.allowlist) })
            let id = UUID().uuidString; s.policies[id] = try s.engine.validatePolicy(policy: p); return id
        }
    }
    func captureText(engineId: String, utf16: [Int64]) async throws -> String {
        try safe {
            let s = try session(engineId)
            guard utf16.count <= s.maxInputBytes else { throw failure("InputTooLarge") }
            let units = try utf16.map { value -> UInt16 in guard let n = UInt16(exactly: value) else { throw failure("InvalidEncoding") }; return n }
            let snapshot = try s.engine.captureUtf16(input: units); let id = snapshot.id(); s.snapshots[id] = snapshot; return id
        }
    }
    func startText(engineId: String, snapshotId: String, policyId: String) async throws -> String {
        try safe {
            let s = try session(engineId); guard s.jobs.count < 64 else { throw failure("ResourceLimit") }
            guard let snapshot = s.snapshots[snapshotId], let policy = s.policies[policyId] else { throw failure("InvalidReference") }
            let job = try s.engine.startText(snapshot: snapshot, policy: policy); let id = job.id(); s.jobs[id] = job; return id
        }
    }
    func result(engineId: String, jobId: String) async throws -> GuardResult {
        let job = try safe { () -> EvaluationHandle in guard let j = try session(engineId).jobs[jobId] else { throw failure("ReleasedReference") }; return j }
        let r: EvaluationResult
        do { r = try await job.result() }
        catch let e as GuardError { throw failure(String(describing: e)) }
        catch { throw failure("InternalFailure") }
        return GuardResult(evaluationId: r.evaluationId, snapshotId: r.snapshotId, policyId: r.policyId, policyVersion: r.policyVersion,
            status: GuardStatus(rawValue: statuses.firstIndex(of: r.status)!)!, action: GuardAction(rawValue: actions.firstIndex(of: r.action)!)!,
            findings: r.findings.map { GuardFinding(startUtf8: Int64($0.startUtf8), endUtf8: Int64($0.endUtf8), startUtf16: Int64($0.startUtf16), endUtf16: Int64($0.endUtf16), detector: GuardDetector(rawValue: detectors.firstIndex(of: $0.detector)!)!, ruleId: $0.ruleId, category: $0.category, evidence: $0.evidence) },
            coverage: r.coverage.map { GuardCoverage(ruleId: $0.ruleId, detector: GuardDetector(rawValue: detectors.firstIndex(of: $0.detector)!)!, required: $0.required, state: GuardCoverageState(rawValue: states.firstIndex(of: $0.state)!)!, processedUtf8Bytes: Int64($0.processedUtf8Bytes), reason: $0.reason) }, warnings: r.warnings, elapsedMicros: Int64(clamping: r.elapsedMicros))
    }
    func cancel(engineId: String, jobId: String) async throws -> GuardCancelAck {
        try safe { guard let j = try session(engineId).jobs[jobId] else { throw failure("ReleasedReference") }; return j.cancel() == .requested ? .requested : .alreadyTerminal }
    }
    func readRedactedText(engineId: String, jobId: String) async throws -> String {
        try safe { guard let j = try session(engineId).jobs[jobId] else { throw failure("ReleasedReference") }; return try j.readRedactedText() }
    }
    func releaseSnapshot(engineId: String, snapshotId: String) async throws { try safe { try session(engineId).snapshots.removeValue(forKey: snapshotId)?.release() } }
    func releasePolicy(engineId: String, policyId: String) async throws { _ = try safe { try session(engineId).policies.removeValue(forKey: policyId) } }
    func releaseJob(engineId: String, jobId: String) async throws { try safe { try session(engineId).jobs.removeValue(forKey: jobId)?.release() } }
    func diagnostics(engineId: String) async throws -> GuardDiagnostics {
        try safe { let d = try session(engineId).engine.diagnostics(); return GuardDiagnostics(schemaVersion: Int64(d.schemaVersion), coreVersion: d.coreVersion, profile: d.profile, completedEvaluations: Int64(clamping: d.completedEvaluations), totalExecutionMicros: Int64(clamping: d.totalExecutionMicros), retainedInputBytes: Int64(d.retainedInputBytes), retainedSnapshots: Int64(d.retainedSnapshots), closing: d.closing) }
    }
    func close(engineId: String) async throws {
        guard let s = sessions[engineId] else { return }
        s.closing = true
        await s.engine.shutdown()
        s.snapshots.values.forEach { $0.release() }
        s.jobs.removeAll(); s.snapshots.removeAll(); s.policies.removeAll(); sessions.removeValue(forKey: engineId)
    }
    func detach() async { detached = true; for id in Array(sessions.keys) { try? await close(engineId: id) } }
}
