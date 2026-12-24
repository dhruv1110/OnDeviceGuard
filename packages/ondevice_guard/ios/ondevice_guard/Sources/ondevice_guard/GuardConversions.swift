import Foundation

// Exhaustive switches make generated enum changes explicit without relying on ordinal order.
extension GuardDetector {
    var nativeValue: Detector {
        switch self {
        case .paymentCard: return .paymentCard
        case .iban: return .iban
        case .usSsn: return .usSsn
        case .githubPat: return .githubPat
        case .privateKey: return .privateKey
        case .customRegex: return .customRegex
        }
    }
}

extension Detector {
    var flutterValue: GuardDetector {
        switch self {
        case .paymentCard: return .paymentCard
        case .iban: return .iban
        case .usSsn: return .usSsn
        case .githubPat: return .githubPat
        case .privateKey: return .privateKey
        case .customRegex: return .customRegex
        }
    }
}

extension GuardAction {
    var nativeValue: Action {
        switch self {
        case .allow: return .allow
        case .warn: return .warn
        case .redact: return .redact
        case .needsReview: return .needsReview
        case .block: return .block
        }
    }
}

extension Action {
    var flutterValue: GuardAction {
        switch self {
        case .allow: return .allow
        case .warn: return .warn
        case .redact: return .redact
        case .needsReview: return .needsReview
        case .block: return .block
        }
    }
}

extension GuardUnavailable {
    var nativeValue: Unavailable {
        switch self {
        case .recordWarning: return .recordWarning
        case .needsReview: return .needsReview
        case .block: return .block
        }
    }
}

extension Status {
    var flutterValue: GuardStatus {
        switch self {
        case .complete: return .complete
        case .incomplete: return .incomplete
        case .canceled: return .canceled
        case .failed: return .failed
        }
    }
}

extension CoverageState {
    var flutterValue: GuardCoverageState {
        switch self {
        case .completed: return .completed
        case .skipped: return .skipped
        case .limitExceeded: return .limitExceeded
        case .failed: return .failed
        case .canceled: return .canceled
        }
    }
}

extension CancelAck {
    var flutterValue: GuardCancelAck {
        switch self {
        case .requested: return .requested
        case .alreadyTerminal: return .alreadyTerminal
        }
    }
}

extension GuardLimits {
    func nativeValue() throws -> Limits {
        func checked(_ value: Int64) throws -> UInt32 {
            guard let result = UInt32(exactly: value) else {
                throw PigeonError(code: "InvalidConfiguration", message: nil, details: nil)
            }
            return result
        }
        return try Limits(
            maxInputBytes: checked(maxInputBytes), maxNormalizedBytes: checked(maxNormalizedBytes),
            maxFindings: checked(maxFindings), maxSnapshots: checked(maxSnapshots),
            maxRetainedBytes: checked(maxRetainedBytes), maxQueuedJobs: checked(maxQueuedJobs),
            deadlineMs: checked(deadlineMs)
        )
    }
}

extension GuardPolicy {
    func nativeValue() -> Policy {
        Policy(id: id, version: version, rules: rules.map { rule in
            Rule(
                id: rule.id, detector: rule.detector.nativeValue, required: rule.required,
                onMatch: rule.onMatch.nativeValue, onUnavailable: rule.onUnavailable.nativeValue,
                pattern: rule.pattern, allowlist: rule.allowlist
            )
        })
    }
}

extension Capabilities {
    func flutterValue() -> GuardCapabilities {
        GuardCapabilities(
            schemaVersion: Int64(schemaVersion), coreVersion: coreVersion, profile: profile,
            detectors: detectors.map { $0.flutterValue }, ibanCountries: ibanCountries,
            models: models, ocr: ocr, images: images, streaming: streaming
        )
    }
}

extension Diagnostics {
    func flutterValue() -> GuardDiagnostics {
        GuardDiagnostics(
            schemaVersion: Int64(schemaVersion), coreVersion: coreVersion, profile: profile,
            completedEvaluations: Int64(clamping: completedEvaluations),
            totalExecutionMicros: Int64(clamping: totalExecutionMicros),
            retainedInputBytes: Int64(retainedInputBytes), retainedSnapshots: Int64(retainedSnapshots),
            closing: closing
        )
    }
}

extension EvaluationResult {
    func flutterValue() -> GuardResult {
        GuardResult(
            evaluationId: evaluationId, snapshotId: snapshotId, policyId: policyId,
            policyVersion: policyVersion, status: status.flutterValue, action: action.flutterValue,
            findings: findings.map { finding in
                GuardFinding(
                    startUtf8: Int64(finding.startUtf8), endUtf8: Int64(finding.endUtf8),
                    startUtf16: Int64(finding.startUtf16), endUtf16: Int64(finding.endUtf16),
                    detector: finding.detector.flutterValue, ruleId: finding.ruleId,
                    category: finding.category, evidence: finding.evidence
                )
            },
            coverage: coverage.map { entry in
                GuardCoverage(
                    ruleId: entry.ruleId, detector: entry.detector.flutterValue,
                    required: entry.required, state: entry.state.flutterValue,
                    processedUtf8Bytes: Int64(entry.processedUtf8Bytes), reason: entry.reason
                )
            },
            warnings: warnings, elapsedMicros: Int64(clamping: elapsedMicros)
        )
    }
}

extension GuardStreamEmitMode {
    var nativeValue: StreamEmitMode {
        switch self {
        case .redactInStream: return .redactInStream
        case .holdOnMatch: return .holdOnMatch
        }
    }
}

extension GuardUnboundedCustomMode {
    var nativeValue: UnboundedCustomMode {
        switch self {
        case .reject: return .reject
        case .bufferUntilFinish: return .bufferUntilFinish
        }
    }
}

extension GuardAdapterProfile {
    var nativeValue: AdapterProfile {
        switch self {
        case .strictLocal: return .strictLocal
        case .managedServices: return .managedServices
        }
    }
}

extension AdapterProfile {
    var flutterValue: GuardAdapterProfile {
        switch self {
        case .strictLocal: return .strictLocal
        case .managedServices: return .managedServices
        }
    }
}

extension GuardAdapterFailureReason {
    var nativeValue: AdapterFailureReason {
        switch self {
        case .adapterUnavailable: return .adapterUnavailable
        case .adapterSafetyRefusal: return .adapterSafetyRefusal
        case .adapterTimeout: return .adapterTimeout
        case .adapterCanceled: return .adapterCanceled
        case .adapterBusy: return .adapterBusy
        case .adapterMemoryLimit: return .adapterMemoryLimit
        case .adapterPolicyMismatch: return .adapterPolicyMismatch
        case .adapterError: return .adapterError
        }
    }
}

extension SubmitAck {
    var flutterValue: GuardSubmitAck {
        switch self {
        case .accepted: return .accepted
        case .alreadyTerminal: return .alreadyTerminal
        }
    }
}

extension GuardStreamConfig {
    func nativeValue() throws -> StreamConfig {
        func checked(_ value: Int64) throws -> UInt32 {
            guard let result = UInt32(exactly: value) else {
                throw PigeonError(code: "InvalidConfiguration", message: nil, details: nil)
            }
            return result
        }
        return try StreamConfig(
            emitMode: emitMode.nativeValue,
            perPushDeadlineMs: checked(perPushDeadlineMs),
            maxSessionBytes: checked(maxSessionBytes),
            maxHoldbackBytes: checked(maxHoldbackBytes),
            maxInvisibleRunBytes: checked(maxInvisibleRunBytes),
            maxGraphemeBytes: checked(maxGraphemeBytes),
            unboundedCustomMode: unboundedCustomMode.nativeValue
        )
    }
}

extension StreamStepResult {
    func flutterValue() -> GuardStreamStep {
        GuardStreamStep(
            held: held,
            text: text,
            withheldUtf8: Int64(withheldUtf8),
            emittedUtf8: Int64(emittedUtf8),
            findingsCount: Int64(findingsCount),
            hadPartialOutput: hadPartialOutput,
            reportJson: reportJson
        )
    }
}

extension StreamFinalResult {
    func flutterValue() -> GuardStreamFinal {
        GuardStreamFinal(
            emittedText: emittedText,
            held: held,
            hadPartialOutput: hadPartialOutput,
            reportJson: reportJson
        )
    }
}

extension EscalationRequest {
    func flutterValue() -> GuardEscalationRequest {
        GuardEscalationRequest(
            schemaVersion: Int64(schemaVersion),
            evaluationId: evaluationId,
            snapshotId: snapshotId,
            requestNonce: requestNonce,
            ruleId: ruleId,
            inputText: inputText,
            requestedCategories: requestedCategories,
            deadlineRemainingMs: Int64(deadlineRemainingMs),
            requiredPrivacyProfile: requiredPrivacyProfile.flutterValue
        )
    }
}
