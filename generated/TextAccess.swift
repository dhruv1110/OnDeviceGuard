// Project-authored transport preflight; detection and policy decisions remain in Rust.
import Foundation

public extension GuardEngine {
    /// Reject oversized strings before FFI copies. Uses a zero-reencode UTF-8 fast path
    /// for native Swift strings and falls back to UTF-16 for bridged `NSString` storage so
    /// unpaired UTF-16 surrogates are always rejected with `GuardError.InvalidEncoding`.
    func captureText(_ text: String) throws -> TextSnapshot {
        let limit = Int(maxInputBytes())
        if let bytes = text.utf8.withContiguousStorageIfAvailable({ buffer -> Data? in
            guard buffer.count <= limit else { return nil }
            return Data(buffer)
        }) {
            guard let bytes else { throw GuardError.InputTooLarge }
            return try captureUtf8(input: bytes)
        }
        let ns = text as NSString
        guard ns.length <= limit else { throw GuardError.InputTooLarge }
        var units = [UInt16](repeating: 0, count: ns.length)
        ns.getCharacters(&units, range: NSRange(location: 0, length: ns.length))
        return try captureUtf16(input: units)
    }
}

/// Reuses a compiled policy. The host owns and shuts down the shared engine.
public actor GuardTextSession: GuardTextSessionProtocol {
    private let engine: GuardEngine
    private var plan: ValidatedPolicy?
    private var active: [String: EvaluationHandle] = [:]

    fileprivate init(engine: GuardEngine, policy: ValidatedPolicy) {
        self.engine = engine
        plan = policy
    }

    internal var underlyingEngine: GuardEngine { engine }

    internal func requirePlan() throws -> ValidatedPolicy {
        guard let plan else { throw GuardError.Closed }
        return plan
    }

    internal func managedJob<T: Sendable>(
        _ text: String,
        read: @Sendable (EvaluationHandle) async throws -> T
    ) async throws -> T {
        try await managed(text, read: read)
    }

    /// The caller owns the cancellable handle.
    public func start(_ text: String) throws -> EvaluationHandle {
        guard let plan else { throw GuardError.Closed }
        let snapshot = try engine.captureText(text)
        defer { snapshot.release() }
        return try engine.startText(snapshot: snapshot, policy: plan)
    }

    private func managed<T: Sendable>(
        _ text: String,
        read: @Sendable (EvaluationHandle) async throws -> T
    ) async throws -> T {
        try Task.checkCancellation()
        let job = try start(text)
        let id = job.id()
        active[id] = job
        defer {
            active.removeValue(forKey: id)
            job.release()
        }
        return try await withTaskCancellationHandler {
            try await read(job)
        } onCancel: {
            _ = job.cancel()
        }
    }

    /// Returns the local v2 report JSON. Never log this value.
    public func evaluate(_ text: String) async throws -> String {
        try await managed(text) { try await $0.packReport() }
    }

    /// Returns a typed local v2 report. Never log this value.
    public func evaluateReport(_ text: String) async throws -> PackReport {
        try PackReport.decode(from: try await evaluate(text))
    }

    /// Atomically returns the typed v2 report and a redacted copy strictly for `complete/redact`.
    public func redact(_ text: String) async throws -> PackRedactionOutcome {
        let raw = try await managed(text) { try await $0.packRedaction() }
        let report = try PackReport.decode(from: raw.reportJson)
        let validArtifact = (raw.redactedText != nil) == (report.status == "complete" && report.action == "redact")
        guard validArtifact else { throw GuardError.InvalidReference }
        return PackRedactionOutcome(report: report, redactedText: raw.redactedText)
    }

    /// Only complete, clean results reach the application callback.
    /// Releases the native evaluation handle before awaiting `onReady`.
    public func submit(
        _ text: String,
        onReady: @Sendable (String) async throws -> Void
    ) async throws -> Bool {
        let accepted = try await managed(text) { try await $0.canSubmit() }
        guard accepted, plan != nil, !engine.diagnostics().closing, !Task.isCancelled else {
            return false
        }
        try await onReady(text)
        return true
    }

    /// Checks independent values under one plan and hands off the captured form once.
    /// Field names are trusted metadata and never submitted to the engine.
    public func submitFields(
        _ values: [String: String],
        expectedFields: Set<String>? = nil,
        onReady: @Sendable ([String: String]) async throws -> Void
    ) async throws -> Bool {
        _ = try requirePlan()
        guard (1...512).contains(values.count) else { throw GuardError.ResourceLimit(reason: "fieldCountQuota") }
        if let expectedFields, expectedFields.count != values.count { return false }
        let limit = Int(engine.maxInputBytes())
        var remaining = 1_048_576
        for (name, text) in values {
            guard (1...128).contains(name.utf8.prefix(129).count) else {
                throw GuardError.ResourceLimit(reason: "fieldNameQuota")
            }
            if let expectedFields, !expectedFields.contains(name) { return false }
            let bytes = text.utf8.prefix(limit + 1).count
            guard bytes <= limit else { throw GuardError.InputTooLarge }
            guard bytes <= remaining else { throw GuardError.ResourceLimit(reason: "batchBytesQuota") }
            remaining -= bytes
        }
        for text in values.values {
            let accepted = try await managed(text) { try await $0.canSubmit() }
            guard accepted, plan != nil, !Task.isCancelled else { return false }
        }
        guard !engine.diagnostics().closing, !Task.isCancelled else { return false }
        try await onReady(values)
        return true
    }

    /// Value-returning variant of `submit(_:onReady:)`.
    public func submitReturning<T: Sendable>(
        _ text: String,
        onReady: @Sendable (String) async throws -> T
    ) async throws -> T? {
        let accepted = try await managed(text) { try await $0.canSubmit() }
        guard accepted, plan != nil, !engine.diagnostics().closing, !Task.isCancelled else {
            return nil
        }
        return try await onReady(text)
    }

    public func close() {
        plan = nil
        for job in active.values { _ = job.cancel() }
    }
}

public extension GuardEngine {
    func textSession(packs: [String]) throws -> GuardTextSession {
        guard (1...128).contains(packs.count), packs.allSatisfy({ $0.utf8.count <= 128 }) else {
            throw GuardError.InvalidPolicy(reason: "policyPackCountQuota")
        }
        let document = try JSONSerialization.data(withJSONObject: [
            "schemaVersion": 2, "id": "session", "version": "1", "packs": packs
        ] as [String: Any])
        return try textSession(document: String(decoding: document, as: UTF8.self))
    }

    func textSession(document: String) throws -> GuardTextSession {
        GuardTextSession(engine: self, policy: try compilePlan(document: document))
    }
}
