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
    var workflows: [String: GuardWorkflow] = [:]
    var streams: [String: StreamSession] = [:]
    var closing = false

    init(_ engine: GuardEngine) {
        self.engine = engine
        maxInputBytes = Int(engine.maxInputBytes())
    }
}

private func callNativeNormalizeLexiconTerm(
    _ term: String,
    _ foldObfuscation: Bool
) throws -> String {
    try normalizeLexiconTerm(term: term, foldObfuscation: foldObfuscation)
}

/// Owns transport references only. The actor serializes admission; Rust owns the worker.
private actor GuardBridge: GuardHostApi {
    private var sessions: [String: Session] = [:]
    private var detached = false

    private func failure(_ code: String, reason: String? = nil) -> PigeonError {
        PigeonError(code: code, message: nil, details: reason)
    }

    private func failure(_ error: GuardError) -> PigeonError {
        switch error {
        case let .InvalidConfiguration(reason): return failure("InvalidConfiguration", reason: reason)
        case let .InvalidPolicy(reason): return failure("InvalidPolicy", reason: reason)
        case let .InvalidRegex(reason): return failure("InvalidRegex", reason: reason)
        case let .UnsupportedCapability(reason): return failure("UnsupportedCapability", reason: reason)
        case .InvalidEncoding: return failure("InvalidEncoding")
        case .InputTooLarge: return failure("InputTooLarge")
        case let .ResourceLimit(reason): return failure("ResourceLimit", reason: reason)
        case .Busy: return failure("Busy")
        case .Closed: return failure("Closed")
        case .InvalidReference: return failure("InvalidReference")
        case .ReleasedReference: return failure("ReleasedReference")
        case .ArtifactUnavailable: return failure("ArtifactUnavailable")
        case .InternalFailure: return failure("InternalFailure")
        }
    }

    private func safe<T>(_ operation: () throws -> T) throws -> T {
        do {
            return try operation()
        } catch let error as PigeonError {
            throw error
        } catch let error as GuardError {
            throw failure(error)
        } catch {
            throw failure("InternalFailure")
        }
    }

    private func session(_ id: String) throws -> Session {
        guard let value = sessions[id], !value.closing else { throw failure("Closed") }
        return value
    }

    func createEngine(limits: GuardLimits?, debugMode: Bool) async throws -> GuardCreated {
        try safe {
            guard !detached else { throw failure("Closed") }
            guard sessions.count < 4 else { throw failure("ResourceLimit") }
            let engine = try GuardEngine(limits: limits?.nativeValue(), showDeveloperNotice: false)
            let id = UUID().uuidString
            sessions[id] = Session(engine)
            if debugMode, let notice = takeDeveloperNotice(debugEnabled: true) {
                print(notice)
            }
            return GuardCreated(engineId: id, capabilities: engine.capabilities().flutterValue())
        }
    }

    func validatePolicy(engineId: String, policy: GuardPolicy) async throws -> String {
        try safe {
            let value = try session(engineId)
            guard value.policies.count < 64 else { throw failure("ResourceLimit") }
            guard !policy.rules.isEmpty && policy.rules.count <= 64 else {
                throw failure("InvalidPolicy")
            }
            let id = UUID().uuidString
            value.policies[id] = try value.engine.validatePolicy(policy: policy.nativeValue())
            return id
        }
    }

    func compilePlan(engineId: String, document: String) async throws -> String {
        try safe {
            let value = try session(engineId)
            guard value.policies.count < 64, document.utf8.count <= 524288 else {
                throw failure("ResourceLimit")
            }
            let id = UUID().uuidString
            value.policies[id] = try value.engine.compilePlan(document: document)
            return id
        }
    }

    func describePlan(engineId: String, policyId: String) async throws -> String {
        try safe {
            guard let policy = try session(engineId).policies[policyId] else {
                throw failure("InvalidReference")
            }
            return policy.describePlan()
        }
    }

    func openWorkflow(engineId: String, policyId: String, candidateId: String?, ttlSeconds: Int64) async throws -> String {
        try safe {
            let value = try session(engineId)
            guard value.workflows.count < 8 else { throw failure("ResourceLimit") }
            guard let policy = value.policies[policyId] else { throw failure("InvalidReference") }
            guard let ttl = UInt32(exactly: ttlSeconds) else { throw failure("InvalidConfiguration") }
            let candidate = try candidateId.map { key in
                guard let candidate = value.policies[key] else { throw failure("InvalidReference") }
                return candidate
            }
            let id = UUID().uuidString
            value.workflows[id] = try value.engine.openWorkflow(policy: policy, candidate: candidate, ttlSeconds: ttl)
            return id
        }
    }

    func runWorkflow(engineId: String, workflowId: String, operation: String, inputs: [String]) async throws -> String {
        let owner = try session(engineId)
        guard let workflow = owner.workflows[workflowId] else { throw failure("ReleasedReference") }
        guard (1...512).contains(inputs.count), inputs.reduce(0, { $0 + $1.utf8.count }) <= owner.maxInputBytes,
              operation == "compare" || inputs.count == 1 else { throw failure("ResourceLimit") }
        do {
            let result: String
            switch operation {
            case "json": result = try await workflow.protectJson(input: inputs[0])
            case "alias": result = try await workflow.pseudonymize(input: inputs[0])
            case "restore": result = try workflow.restoreLocal(reply: inputs[0])
            case "compare": result = try await workflow.compare(samples: inputs)
            default: throw failure("InvalidConfiguration")
            }
            guard !owner.closing, owner.workflows[workflowId] != nil else { throw failure("Closed") }
            return result
        } catch let error as GuardError { throw failure(error) }
          catch let error as PigeonError { throw error }
          catch { throw failure("InternalFailure") }
    }

    func releaseWorkflow(engineId: String, workflowId: String) async throws {
        try session(engineId).workflows.removeValue(forKey: workflowId)?.release()
    }

    func packCatalog(engineId: String) async throws -> String {
        try safe { try session(engineId).engine.packCatalog() }
    }

    func packReport(engineId: String, jobId: String) async throws -> String {
        let job = try safe { () -> EvaluationHandle in
            guard let job = try session(engineId).jobs[jobId] else { throw failure("ReleasedReference") }
            return job
        }
        do {
            return try await job.packReport()
        } catch let error as GuardError {
            throw failure(error)
        } catch {
            throw failure("InternalFailure")
        }
    }

    func captureText(engineId: String, utf16: [Int64]) async throws -> String {
        try safe {
            let value = try session(engineId)
            guard utf16.count <= value.maxInputBytes else { throw failure("InputTooLarge") }
            let units = try utf16.map { value -> UInt16 in
                guard let unit = UInt16(exactly: value) else { throw failure("InvalidEncoding") }
                return unit
            }
            let snapshot = try value.engine.captureUtf16(input: units)
            let id = snapshot.id()
            value.snapshots[id] = snapshot
            return id
        }
    }

    func startText(engineId: String, snapshotId: String, policyId: String, preview: Bool) async throws -> String {
        try safe {
            let value = try session(engineId)
            guard value.jobs.count < 64 else { throw failure("ResourceLimit") }
            guard let snapshot = value.snapshots[snapshotId], let policy = value.policies[policyId] else {
                throw failure("InvalidReference")
            }
            let job = try preview
                ? value.engine.startPreview(snapshot: snapshot, policy: policy)
                : value.engine.startText(snapshot: snapshot, policy: policy)
            let id = job.id()
            value.jobs[id] = job
            return id
        }
    }

    func result(engineId: String, jobId: String) async throws -> GuardResult {
        let job = try safe { () -> EvaluationHandle in
            guard let value = try session(engineId).jobs[jobId] else {
                throw failure("ReleasedReference")
            }
            return value
        }
        // A strong Swift reference keeps the wrapper alive across actor reentrancy and shutdown.
        do {
            return try await job.result().flutterValue()
        } catch let error as GuardError {
            throw failure(error)
        } catch {
            throw failure("InternalFailure")
        }
    }

    func cancel(engineId: String, jobId: String) async throws -> GuardCancelAck {
        try safe {
            guard let job = try session(engineId).jobs[jobId] else { throw failure("ReleasedReference") }
            return job.cancel().flutterValue
        }
    }

    func readRedactedText(engineId: String, jobId: String) async throws -> String {
        try safe {
            guard let job = try session(engineId).jobs[jobId] else { throw failure("ReleasedReference") }
            return try job.readRedactedText()
        }
    }

    func releaseSnapshot(engineId: String, snapshotId: String) async throws {
        try safe { try session(engineId).snapshots.removeValue(forKey: snapshotId)?.release() }
    }

    func releasePolicy(engineId: String, policyId: String) async throws {
        _ = try safe { try session(engineId).policies.removeValue(forKey: policyId) }
    }

    func releaseJob(engineId: String, jobId: String) async throws {
        try safe { try session(engineId).jobs.removeValue(forKey: jobId)?.release() }
    }

    func diagnostics(engineId: String) async throws -> GuardDiagnostics {
        try safe { try session(engineId).engine.diagnostics().flutterValue() }
    }

    func close(engineId: String) async throws {
        guard let value = sessions[engineId] else { return }
        value.closing = true
        value.workflows.values.forEach { $0.release() }
        value.workflows.removeAll()
        value.streams.values.forEach { _ = $0.cancel() }
        await value.engine.shutdown()
        value.streams.values.forEach { $0.release() }
        value.snapshots.values.forEach { $0.release() }
        value.streams.removeAll()
        value.jobs.removeAll()
        value.snapshots.removeAll()
        value.policies.removeAll()
        sessions.removeValue(forKey: engineId)
    }

    func startStream(
        engineId: String,
        policyId: String,
        config: GuardStreamConfig?
    ) async throws -> String {
        try safe {
            let value = try session(engineId)
            guard value.streams.count < 8 else { throw failure("ResourceLimit") }
            guard let policy = value.policies[policyId] else { throw failure("InvalidReference") }
            let stream = try value.engine.startStream(
                policy: policy,
                config: try config?.nativeValue()
            )
            let id = stream.id()
            value.streams[id] = stream
            return id
        }
    }

    func pushStreamUtf8(
        engineId: String,
        streamId: String,
        bytes: FlutterStandardTypedData
    ) async throws -> GuardStreamStep {
        try safe {
            guard let stream = try session(engineId).streams[streamId] else {
                throw failure("ReleasedReference")
            }
            return try stream.pushUtf8(bytes: bytes.data).flutterValue()
        }
    }

    func finishStream(engineId: String, streamId: String) async throws -> GuardStreamFinal {
        try safe {
            guard let stream = try session(engineId).streams[streamId] else {
                throw failure("ReleasedReference")
            }
            return try stream.finish().flutterValue()
        }
    }

    func cancelStream(engineId: String, streamId: String) async throws -> GuardCancelAck {
        try safe {
            guard let stream = try session(engineId).streams[streamId] else {
                throw failure("ReleasedReference")
            }
            return stream.cancel().flutterValue
        }
    }

    func releaseStream(engineId: String, streamId: String) async throws {
        try safe { try session(engineId).streams.removeValue(forKey: streamId)?.release() }
    }

    func setMaxPendingEscalations(engineId: String, maxPending: Int64) async throws {
        try safe {
            guard let count = UInt32(exactly: maxPending) else {
                throw failure("InvalidConfiguration")
            }
            try session(engineId).engine.setMaxPendingEscalations(max: count)
        }
    }

    func awaitEscalation(
        engineId: String,
        jobId: String,
        adapterProfile: GuardAdapterProfile
    ) async throws -> GuardEscalationRequest? {
        let job = try safe { () -> EvaluationHandle in
            guard let job = try session(engineId).jobs[jobId] else {
                throw failure("ReleasedReference")
            }
            return job
        }
        do {
            return try await job.awaitEscalation(adapterProfile: adapterProfile.nativeValue)?.flutterValue()
        } catch let error as GuardError {
            throw failure(error)
        } catch {
            throw failure("InternalFailure")
        }
    }

    func submitEscalationVerdictJson(
        engineId: String,
        jobId: String,
        verdictJson: String
    ) async throws -> GuardSubmitAck {
        try safe {
            guard let job = try session(engineId).jobs[jobId] else {
                throw failure("ReleasedReference")
            }
            return try job.submitEscalationVerdictJson(json: verdictJson).flutterValue
        }
    }

    func failEscalation(
        engineId: String,
        jobId: String,
        requestNonce: String,
        reason: GuardAdapterFailureReason
    ) async throws -> GuardSubmitAck {
        try safe {
            guard let job = try session(engineId).jobs[jobId] else {
                throw failure("ReleasedReference")
            }
            return try job.failEscalation(
                requestNonce: requestNonce,
                reason: reason.nativeValue
            ).flutterValue
        }
    }

    func exportImpactMetrics(engineId: String) async throws -> String {
        try safe { try session(engineId).engine.exportImpactMetrics() }
    }

    func exportDiagnosticsBundle(engineId: String) async throws -> String {
        try safe { try session(engineId).engine.exportDiagnosticsBundle() }
    }

    func normalizeLexiconTerm(term: String, foldObfuscation: Bool) async throws -> String {
        try safe {
            try callNativeNormalizeLexiconTerm(term, foldObfuscation)
        }
    }

    func detach() async {
        detached = true
        for id in Array(sessions.keys) { try? await close(engineId: id) }
    }
}
