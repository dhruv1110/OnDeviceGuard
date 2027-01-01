// Project-authored zero-dependency Phase-2 local LLM escalation wrappers for Swift.
// Verdict validation, timeout enforcement, and privacy gates remain in Rust.
import Foundation

/// Closed vocabulary of semantic categories supported by local LLM escalation (`schemaVersion: 3`).
public enum SemanticCategory: String, Codable, Sendable, Equatable, CaseIterable {
    case promptInjection
    case harassment
    case hateSpeech
    case selfHarm
    case sexualExplicit
    case clinicalContext
    case profanity
    case threat
    case selfHarmEncouragement
    case selfHarmDisclosure
}

/// Policy behavior when an OS/local LLM harness triggers its own built-in safety refusal.
public enum SafetyRefusalBehavior: String, Codable, Sendable, Equatable {
    case needsReview
    case block
    case useOnUnavailable
}

/// Category-specific action and scored verdict threshold.
public struct CategoryPolicySpec: Sendable, Equatable {
    public let category: SemanticCategory
    public let onMatch: Action
    public let threshold: Double
    public init(_ category: SemanticCategory, onMatch: Action, threshold: Double = 0.5) {
        self.category = category
        self.onMatch = onMatch
        self.threshold = threshold
    }
}

/// Policy configuration for an optional Phase-2 local LLM semantic escalation rule (`schemaVersion: 3`).
public struct SemanticEscalationRuleSpec: Sendable, Equatable, CustomStringConvertible, CustomDebugStringConvertible {
    public var description: String { "SemanticEscalationRuleSpec" }
    public var debugDescription: String { description }

    public let id: String
    public let categories: [SemanticCategory]
    public let categoryPolicies: [CategoryPolicySpec]
    public let required: Bool
    public let onMatch: Action
    public let onUnavailable: Unavailable
    public let onSafetyRefusal: SafetyRefusalBehavior
    /// Local model document from the offline trainer. Validated by Rust.
    public let compactModelJson: String?
    public let threshold: Double
    public let preRedactTier0: Bool
    public let maxInputBytes: UInt32
    public let timeoutMs: UInt32
    public let privacyProfile: AdapterProfile

    public init(
        id: String,
        categories: [SemanticCategory],
        categoryPolicies: [CategoryPolicySpec] = [],
        required: Bool = true,
        onMatch: Action = .block,
        onUnavailable: Unavailable = .needsReview,
        onSafetyRefusal: SafetyRefusalBehavior = .needsReview,
        threshold: Double = 0.5,
        compactModelJson: String? = nil,
        preRedactTier0: Bool = true,
        maxInputBytes: UInt32 = 8_192,
        timeoutMs: UInt32 = 3_000,
        privacyProfile: AdapterProfile = .strictLocal
    ) {
        self.id = id
        self.categories = categories
        self.categoryPolicies = categoryPolicies
        self.required = required
        self.onMatch = onMatch
        self.onUnavailable = onUnavailable
        self.onSafetyRefusal = onSafetyRefusal
        self.threshold = threshold
        self.compactModelJson = compactModelJson
        self.preRedactTier0 = preRedactTier0
        self.maxInputBytes = maxInputBytes
        self.timeoutMs = timeoutMs
        self.privacyProfile = privacyProfile
    }

    internal func toJsonObject() -> [String: Any] {
        var object: [String: Any] = [
            "id": id,
            "categories": categories.map(\.rawValue),
            "required": required,
            "onMatch": actionWire(onMatch),
            "onUnavailable": unavailableWire(onUnavailable),
            "onSafetyRefusal": onSafetyRefusal.rawValue,
            "threshold": threshold,
            "preRedactTier0": preRedactTier0,
            "maxInputBytes": maxInputBytes,
            "timeoutMs": timeoutMs,
            "privacyProfile": adapterProfileWire(privacyProfile),
        ]
        if !categoryPolicies.isEmpty {
            object["categoryPolicies"] = categoryPolicies.map { policy -> [String: Any] in
                ["category": policy.category.rawValue, "onMatch": actionWire(policy.onMatch), "threshold": policy.threshold]
            }
        }
        if let compactModelJson {
            object["trigger"] = ["type": "compactCascade", "model": compactModelJson]
        }
        return object
    }
}

/// Content-free error thrown by a `GuardEscalator` implementation to report a closed failure reason.
public struct GuardEscalatorFailure: Error, Sendable, Equatable, CustomStringConvertible {
    public let reason: AdapterFailureReason

    public init(_ reason: AdapterFailureReason) {
        self.reason = reason
    }

    public var description: String {
        "GuardEscalatorFailure(\(reason))"
    }
}

/// Mutually exclusive per-category verdict emitted by a local LLM harness.
public enum EscalationCategoryVerdict: Sendable, Equatable {
    /// Discrete classification for OS/binary harnesses without calibrated logprobs.
    case discrete(category: String, flagged: Bool)
    /// Calibrated probability score in `[0.0, 1.0]` compared against `rule.threshold`.
    case scored(category: String, score: Double)

    fileprivate func toJsonObject() -> [String: Any] {
        switch self {
        case let .discrete(category, flagged):
            return ["kind": "discrete", "category": category, "flagged": flagged]
        case let .scored(category, score):
            return ["kind": "scored", "category": category, "score": score]
        }
    }
}

/// Nonce-bound structured verdict returned by a `GuardEscalator`.
public struct EscalationVerdictPayload: Sendable, Equatable, CustomStringConvertible {
    public let evaluationId: String
    public let snapshotId: String
    public let requestNonce: String
    public let categories: [EscalationCategoryVerdict]

    public init(
        evaluationId: String,
        snapshotId: String,
        requestNonce: String,
        categories: [EscalationCategoryVerdict]
    ) {
        self.evaluationId = evaluationId
        self.snapshotId = snapshotId
        self.requestNonce = requestNonce
        self.categories = categories
    }

    public static func forRequest(
        _ request: EscalationRequest,
        categories: [EscalationCategoryVerdict]
    ) -> EscalationVerdictPayload {
        EscalationVerdictPayload(
            evaluationId: request.evaluationId,
            snapshotId: request.snapshotId,
            requestNonce: request.requestNonce,
            categories: categories
        )
    }

    public func toJson() throws -> String {
        let obj: [String: Any] = [
            "evaluationId": evaluationId,
            "snapshotId": snapshotId,
            "requestNonce": requestNonce,
            "categories": categories.map { $0.toJsonObject() },
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: obj) else {
            throw GuardEscalatorFailure(.adapterError)
        }
        return String(decoding: data, as: UTF8.self)
    }

    public var description: String {
        "EscalationVerdictPayload(categories: \(categories.count))"
    }
}

public extension EscalationRequest {
    /// Wraps `inputText` in per-request nonce-bound delimiters for host LLM prompt templates.
    func buildIsolatedInput() -> String {
        "<UNTRUSTED_INPUT nonce=\"\(requestNonce)\">\n\(inputText)\n</UNTRUSTED_INPUT nonce=\"\(requestNonce)\">"
    }
}

/// Zero-dependency contract for integrating any on-device LLM runtime (Apple Foundation Models,
/// LiteRT-LM, `llama.cpp`, etc.) into OnDeviceGuard's fail-closed Phase-2 semantic escalation.
public protocol GuardEscalator: Sendable {
    /// Operational privacy profile checked by Rust **on pull** before releasing `inputText`.
    var profile: AdapterProfile { get }

    /// Evaluates `request` using an on-device LLM harness and returns a nonce-bound verdict.
    func evaluate(_ request: EscalationRequest) async throws -> EscalationVerdictPayload
}

/// Closure-backed `GuardEscalator` helper.
public struct ClosureGuardEscalator: GuardEscalator {
    public let profile: AdapterProfile
    private let handler: @Sendable (EscalationRequest) async throws -> EscalationVerdictPayload

    public init(
        profile: AdapterProfile = .strictLocal,
        handler: @escaping @Sendable (EscalationRequest) async throws -> EscalationVerdictPayload
    ) {
        self.profile = profile
        self.handler = handler
    }

    public func evaluate(_ request: EscalationRequest) async throws -> EscalationVerdictPayload {
        try await handler(request)
    }
}

/// Chains multiple local LLM escalators in priority order.
///
/// Falls through ONLY on runtime unavailability (`adapterUnavailable`, `adapterMemoryLimit`,
/// `adapterBusy`). Safety refusals, timeouts, cancellations, and policy mismatches are never bypassed.
/// Combined `profile` is `.strictLocal` only when every adapter declares `.strictLocal`.
public struct FallbackGuardEscalator: GuardEscalator {
    private let adapters: [any GuardEscalator]
    public let profile: AdapterProfile

    public init(_ adapters: [any GuardEscalator]) {
        self.adapters = adapters
        self.profile = (!adapters.isEmpty && adapters.allSatisfy { $0.profile == .strictLocal })
            ? .strictLocal
            : .managedServices
    }

    private static func isRecoverable(_ reason: AdapterFailureReason) -> Bool {
        switch reason {
        case .adapterUnavailable, .adapterMemoryLimit, .adapterBusy:
            return true
        case .adapterSafetyRefusal, .adapterTimeout, .adapterCanceled, .adapterPolicyMismatch, .adapterError:
            return false
        }
    }

    public func evaluate(_ request: EscalationRequest) async throws -> EscalationVerdictPayload {
        guard !adapters.isEmpty else {
            throw GuardEscalatorFailure(.adapterUnavailable)
        }
        var lastRecoverable: GuardEscalatorFailure?
        for adapter in adapters {
            do {
                return try await adapter.evaluate(request)
            } catch let failure as GuardEscalatorFailure {
                if !Self.isRecoverable(failure.reason) {
                    throw failure
                }
                lastRecoverable = failure
            }
        }
        throw lastRecoverable ?? GuardEscalatorFailure(.adapterUnavailable)
    }
}

public extension GuardTextSession {
    /// Evaluates `text` through Tier-0 deterministic rules and, when configured (`schemaVersion: 3`),
    /// drives Phase-2 local LLM escalation using `escalator` under Rust's fail-closed gates.
    func evaluateWithEscalator(
        _ text: String,
        escalator: any GuardEscalator
    ) async throws -> PackReport {
        let json = try await managedJob(text) { job in
            async let reportTask = job.packReport()
            let escalationTask = Task {
                guard let request = try await job.awaitEscalation(adapterProfile: escalator.profile) else {
                    return
                }
                do {
                    let verdict = try await escalator.evaluate(request)
                    let payload = try verdict.toJson()
                    _ = try job.submitEscalationVerdictJson(json: payload)
                } catch is CancellationError {
                    _ = try? job.failEscalation(requestNonce: request.requestNonce, reason: .adapterCanceled)
                } catch let failure as GuardEscalatorFailure {
                    _ = try? job.failEscalation(requestNonce: request.requestNonce, reason: failure.reason)
                } catch {
                    _ = try? job.failEscalation(requestNonce: request.requestNonce, reason: .adapterError)
                }
            }
            defer { escalationTask.cancel() }
            let wire = try await reportTask
            escalationTask.cancel()
            _ = try? await escalationTask.value
            return wire
        }
        return try PackReport.decode(from: json)
    }
}

internal func adapterProfileWire(_ profile: AdapterProfile) -> String {
    switch profile {
    case .strictLocal: return "strictLocal"
    case .managedServices: return "managedServices"
    }
}
