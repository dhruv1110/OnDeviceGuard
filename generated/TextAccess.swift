// Project-authored transport preflight; detection and policy decisions remain in Rust.
import Foundation

public extension GuardEngine {
    /// Reject oversized strings before creating the UTF-16 array and FFI copies.
    func captureText(_ text: String) throws -> TextSnapshot {
        guard text.utf8.count <= Int(maxInputBytes()) else { throw GuardError.InputTooLarge }
        return try captureUtf16(input: Array(text.utf16))
    }
}

/// Reuses a compiled policy. The host owns and shuts down the shared engine.
public actor GuardTextSession {
    private let engine: GuardEngine
    private var plan: ValidatedPolicy?
    private var active: [String: EvaluationHandle] = [:]

    fileprivate init(engine: GuardEngine, policy: ValidatedPolicy) {
        self.engine = engine
        plan = policy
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

    /// Only complete, clean results reach the application callback.
    public func submit(_ text: String, onReady: @Sendable (String) -> Void) async throws -> Bool {
        let accepted = try await managed(text) { try await $0.canSubmit() }
        guard accepted, plan != nil, !engine.diagnostics().closing, !Task.isCancelled else {
            return false
        }
        onReady(text)
        return true
    }

    public func close() {
        plan = nil
        for job in active.values { _ = job.cancel() }
    }
}

public extension GuardEngine {
    func textSession(packs: [String]) throws -> GuardTextSession {
        guard (1...128).contains(packs.count), packs.allSatisfy({ $0.utf8.count <= 128 }) else {
            throw GuardError.InvalidPolicy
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
