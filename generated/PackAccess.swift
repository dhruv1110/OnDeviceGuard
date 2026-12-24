// Project-authored typed v2 pack models, policy builder and session protocol.
// Detection, policy decisions and redaction remain in the Rust core.
import Foundation

/// A single candidate finding in a v2 pack report. Never log caller rule IDs or spans with text.
public struct PackFinding: Codable, Sendable, Equatable, CustomStringConvertible {
    public let startUtf8: UInt32
    public let endUtf8: UInt32
    public let startUtf16: UInt32
    public let endUtf16: UInt32
    public let detector: String
    public let ruleId: String
    public let category: String
    public let evidence: String

    public init(
        startUtf8: UInt32,
        endUtf8: UInt32,
        startUtf16: UInt32,
        endUtf16: UInt32,
        detector: String,
        ruleId: String,
        category: String,
        evidence: String
    ) {
        self.startUtf8 = startUtf8
        self.endUtf8 = endUtf8
        self.startUtf16 = startUtf16
        self.endUtf16 = endUtf16
        self.detector = detector
        self.ruleId = ruleId
        self.category = category
        self.evidence = evidence
    }

    public var description: String {
        "PackFinding(category: \(category), evidence: \(evidence))"
    }
}

/// Per-rule coverage entry in a v2 pack report.
public struct PackCoverage: Codable, Sendable, Equatable, CustomStringConvertible {
    public let ruleId: String
    public let detector: String
    public let required: Bool
    public let state: String
    public let processedUtf8Bytes: UInt32
    public let reason: String?

    public init(
        ruleId: String,
        detector: String,
        required: Bool,
        state: String,
        processedUtf8Bytes: UInt32,
        reason: String?
    ) {
        self.ruleId = ruleId
        self.detector = detector
        self.required = required
        self.state = state
        self.processedUtf8Bytes = processedUtf8Bytes
        self.reason = reason
    }

    public var description: String {
        "PackCoverage(state: \(state), required: \(required))"
    }
}

/// Typed local v2 report decoded from Rust `packReport()` JSON.
/// Policy/rule labels are private; never log raw reports.
public struct PackReport: Codable, Sendable, Equatable, CustomStringConvertible {
    public let schemaVersion: UInt32
    public let evaluationId: String
    public let snapshotId: String
    public let policyId: String
    public let policyVersion: String
    public let status: String
    public let action: String
    public let canSubmit: Bool
    public let packs: [String]
    public let findings: [PackFinding]
    public let coverage: [PackCoverage]
    public let warnings: [String]
    public let elapsedMicros: UInt64
    public let queueWaitMicros: UInt64
    public let escalationMicros: UInt64

    public init(
        schemaVersion: UInt32 = 2,
        evaluationId: String,
        snapshotId: String,
        policyId: String,
        policyVersion: String,
        status: String,
        action: String,
        canSubmit: Bool,
        packs: [String],
        findings: [PackFinding],
        coverage: [PackCoverage],
        warnings: [String],
        elapsedMicros: UInt64,
        queueWaitMicros: UInt64 = 0,
        escalationMicros: UInt64 = 0
    ) {
        self.schemaVersion = schemaVersion
        self.evaluationId = evaluationId
        self.snapshotId = snapshotId
        self.policyId = policyId
        self.policyVersion = policyVersion
        self.status = status
        self.action = action
        self.canSubmit = canSubmit
        self.packs = packs
        self.findings = findings
        self.coverage = coverage
        self.warnings = warnings
        self.elapsedMicros = elapsedMicros
        self.queueWaitMicros = queueWaitMicros
        self.escalationMicros = escalationMicros
    }

    private enum CodingKeys: String, CodingKey {
        case schemaVersion, evaluationId, snapshotId, policyId, policyVersion
        case status, action, canSubmit, packs, findings, coverage, warnings
        case elapsedMicros, queueWaitMicros, escalationMicros
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        schemaVersion = try c.decode(UInt32.self, forKey: .schemaVersion)
        evaluationId = try c.decode(String.self, forKey: .evaluationId)
        snapshotId = try c.decode(String.self, forKey: .snapshotId)
        policyId = try c.decode(String.self, forKey: .policyId)
        policyVersion = try c.decode(String.self, forKey: .policyVersion)
        status = try c.decode(String.self, forKey: .status)
        action = try c.decode(String.self, forKey: .action)
        canSubmit = try c.decode(Bool.self, forKey: .canSubmit)
        packs = try c.decode([String].self, forKey: .packs)
        findings = try c.decode([PackFinding].self, forKey: .findings)
        coverage = try c.decode([PackCoverage].self, forKey: .coverage)
        warnings = try c.decode([String].self, forKey: .warnings)
        elapsedMicros = try c.decode(UInt64.self, forKey: .elapsedMicros)
        queueWaitMicros = try c.decodeIfPresent(UInt64.self, forKey: .queueWaitMicros) ?? 0
        escalationMicros = try c.decodeIfPresent(UInt64.self, forKey: .escalationMicros) ?? 0
    }

    /// Fixed SDK categories matched in this report (content-free, no caller rule IDs).
    public var matchedCategories: Set<String> {
        Set(findings.map(\.category))
    }

    /// Returns a strictly content-free dictionary safe for structured host logging (PRD FR-2).
    /// Excludes matched text, caller policy/rule labels, and raw findings.
    public func toSafeLogMap() -> [String: Any] {
        [
            "evaluationId": evaluationId,
            "status": status,
            "action": action,
            "canSubmit": canSubmit,
            "findingCount": findings.count,
            "warningCount": warnings.count,
            "matchedCategories": Array(matchedCategories).sorted(),
            "elapsedMicros": elapsedMicros,
            "queueWaitMicros": queueWaitMicros,
            "escalationMicros": escalationMicros,
        ]
    }

    public var description: String {
        "PackReport(status: \(status), action: \(action), canSubmit: \(canSubmit), findings: \(findings.count))"
    }

    public static func decode(from json: String) throws -> PackReport {
        do {
            let report = try JSONDecoder().decode(PackReport.self, from: Data(json.utf8))
            guard report.schemaVersion == 2 else { throw GuardError.InvalidReference }
            return report
        } catch let err as GuardError {
            throw err
        } catch {
            throw GuardError.InvalidReference
        }
    }
}

/// Atomic v2 redaction outcome. `redactedText` is non-nil strictly for `complete/redact`.
public struct PackRedactionOutcome: Sendable, Equatable, CustomStringConvertible {
    public let report: PackReport
    public let redactedText: String?

    public init(report: PackReport, redactedText: String?) {
        self.report = report
        self.redactedText = redactedText
    }

    public var description: String {
        "PackRedactionOutcome(status: \(report.status), action: \(report.action), hasRedactedText: \(redactedText != nil))"
    }
}

/// Public descriptor for an embedded detector.
public struct PackDetectorDescriptor: Codable, Sendable, Equatable {
    public let id: String
    public let category: String
    public let label: String
    public let view: String
    public let coverage: String
    public let evidence: String
    public let algorithm: String
}

/// Public entry for an official pinned pack.
public struct PackCatalogEntry: Codable, Sendable, Equatable {
    public let id: String
    public let detectors: [String]
    public let includes: [String]
}

/// Embedded official pack and detector catalog for this binary.
public struct PackCatalog: Codable, Sendable, Equatable {
    public let schemaVersion: UInt32
    public let detectors: [PackDetectorDescriptor]
    public let packs: [PackCatalogEntry]
}

/// Boundary matching mode for `termList@v1` lexicon rules.
public enum PackLexiconMatchMode: String, Codable, Sendable, Equatable {
    case wholeWord
    case substring
}

/// Declaration of a single v2/v3 rule inside a local application pack.
public struct PackRuleSpec: Sendable, Equatable {
    public let id: String
    public let detector: String
    public let required: Bool
    public let onMatch: Action
    public let onUnavailable: Unavailable
    public let pattern: String?
    public let terms: [String]
    public let matchMode: PackLexiconMatchMode?
    public let foldObfuscation: Bool?
    public let allowlist: [String]

    public init(
        id: String,
        detector: String,
        required: Bool = true,
        onMatch: Action = .redact,
        onUnavailable: Unavailable = .needsReview,
        pattern: String? = nil,
        terms: [String] = [],
        matchMode: PackLexiconMatchMode? = nil,
        foldObfuscation: Bool? = nil,
        allowlist: [String] = []
    ) {
        self.id = id
        self.detector = detector
        self.required = required
        self.onMatch = onMatch
        self.onUnavailable = onUnavailable
        self.pattern = pattern
        self.terms = terms
        self.matchMode = matchMode
        self.foldObfuscation = foldObfuscation
        self.allowlist = allowlist
    }

    public static func customRegex(
        id: String,
        pattern: String,
        required: Bool = true,
        onMatch: Action = .block,
        onUnavailable: Unavailable = .needsReview,
        allowlist: [String] = []
    ) -> PackRuleSpec {
        PackRuleSpec(
            id: id,
            detector: GuardDetectors.customRegexV1,
            required: required,
            onMatch: onMatch,
            onUnavailable: onUnavailable,
            pattern: pattern,
            allowlist: allowlist
        )
    }

    /// Declares a bounded multilingual Aho-Corasick lexicon rule (`termList@v1`).
    public static func termList(
        id: String,
        terms: [String],
        required: Bool = true,
        onMatch: Action = .redact,
        onUnavailable: Unavailable = .needsReview,
        matchMode: PackLexiconMatchMode = .wholeWord,
        foldObfuscation: Bool = true,
        allowlist: [String] = []
    ) -> PackRuleSpec {
        PackRuleSpec(
            id: id,
            detector: GuardDetectors.termListV1,
            required: required,
            onMatch: onMatch,
            onUnavailable: onUnavailable,
            terms: terms,
            matchMode: matchMode,
            foldObfuscation: foldObfuscation,
            allowlist: allowlist
        )
    }

    fileprivate func toJsonObject() -> [String: Any] {
        var obj: [String: Any] = [
            "id": id,
            "detector": detector,
            "required": required,
            "onMatch": actionWire(onMatch),
            "onUnavailable": unavailableWire(onUnavailable),
            "allowlist": allowlist,
        ]
        if let pattern { obj["pattern"] = pattern }
        if !terms.isEmpty { obj["terms"] = terms }
        if let matchMode { obj["matchMode"] = matchMode.rawValue }
        if let foldObfuscation { obj["foldObfuscation"] = foldObfuscation }
        return obj
    }
}

/// Local application pack definition (`com.example.name@v1`).
public struct PackDefinitionSpec: Sendable, Equatable {
    public let id: String
    public let includes: [String]
    public let rules: [PackRuleSpec]

    public init(id: String, version: Int, includes: [String] = [], rules: [PackRuleSpec] = []) {
        self.id = "\(id)@v\(version)"
        self.includes = includes
        self.rules = rules
    }

    fileprivate func toJsonObject() -> [String: Any] {
        [
            "id": id,
            "includes": includes,
            "rules": rules.map { $0.toJsonObject() },
        ]
    }
}

/// Detector-wide action/fallback override inside a v2 policy document.
public struct PackOverrideSpec: Sendable, Equatable {
    public let detector: String
    public let onMatch: Action?
    public let onUnavailable: Unavailable?

    public init(detector: String, onMatch: Action? = nil, onUnavailable: Unavailable? = nil) {
        self.detector = detector
        self.onMatch = onMatch
        self.onUnavailable = onUnavailable
    }

    fileprivate func toJsonObject() -> [String: Any] {
        var obj: [String: Any] = ["detector": detector]
        if let onMatch { obj["onMatch"] = actionWire(onMatch) }
        if let onUnavailable { obj["onUnavailable"] = unavailableWire(onUnavailable) }
        return obj
    }
}

/// Immutable fluent builder for schemaVersion 2/3 local policy JSON documents.
public struct PackPolicyBuilder: Sendable, Equatable {
    public let id: String
    public let version: String
    public let mandatory: [String]
    public let packs: [String]
    public let definitions: [PackDefinitionSpec]
    public let exclude: [String]
    public let overrides: [PackOverrideSpec]
    public let semanticEscalation: SemanticEscalationRuleSpec?

    public init(
        id: String = "default",
        version: String = "1",
        mandatory: [String] = [],
        packs: [String] = [],
        definitions: [PackDefinitionSpec] = [],
        exclude: [String] = [],
        overrides: [PackOverrideSpec] = [],
        semanticEscalation: SemanticEscalationRuleSpec? = nil
    ) {
        self.id = id
        self.version = version
        self.mandatory = mandatory
        self.packs = packs
        self.definitions = definitions
        self.exclude = exclude
        self.overrides = overrides
        self.semanticEscalation = semanticEscalation
    }

    public func addingMandatory(_ packId: String) -> PackPolicyBuilder {
        PackPolicyBuilder(
            id: id, version: version, mandatory: mandatory + [packId],
            packs: packs, definitions: definitions, exclude: exclude, overrides: overrides,
            semanticEscalation: semanticEscalation
        )
    }

    public func including(_ packId: String) -> PackPolicyBuilder {
        PackPolicyBuilder(
            id: id, version: version, mandatory: mandatory,
            packs: packs + [packId], definitions: definitions, exclude: exclude, overrides: overrides,
            semanticEscalation: semanticEscalation
        )
    }

    public func defining(_ definition: PackDefinitionSpec, include: Bool = true) -> PackPolicyBuilder {
        PackPolicyBuilder(
            id: id, version: version, mandatory: mandatory,
            packs: include ? packs + [definition.id] : packs,
            definitions: definitions + [definition],
            exclude: exclude, overrides: overrides,
            semanticEscalation: semanticEscalation
        )
    }

    public func excluding(_ detectorId: String) -> PackPolicyBuilder {
        PackPolicyBuilder(
            id: id, version: version, mandatory: mandatory,
            packs: packs, definitions: definitions, exclude: exclude + [detectorId], overrides: overrides,
            semanticEscalation: semanticEscalation
        )
    }

    public func overriding(
        _ detectorId: String,
        onMatch: Action? = nil,
        onUnavailable: Unavailable? = nil
    ) -> PackPolicyBuilder {
        PackPolicyBuilder(
            id: id, version: version, mandatory: mandatory,
            packs: packs, definitions: definitions, exclude: exclude,
            overrides: overrides + [PackOverrideSpec(detector: detectorId, onMatch: onMatch, onUnavailable: onUnavailable)],
            semanticEscalation: semanticEscalation
        )
    }

    public func withSemanticEscalation(_ rule: SemanticEscalationRuleSpec) -> PackPolicyBuilder {
        PackPolicyBuilder(
            id: id, version: version, mandatory: mandatory,
            packs: packs, definitions: definitions, exclude: exclude,
            overrides: overrides, semanticEscalation: rule
        )
    }

    public func buildJson() throws -> String {
        var obj: [String: Any] = [
            "schemaVersion": semanticEscalation != nil ? 3 : 2,
            "id": id,
            "version": version,
            "mandatory": mandatory,
            "packs": packs,
            "definitions": definitions.map { $0.toJsonObject() },
            "exclude": exclude,
            "overrides": overrides.map { $0.toJsonObject() },
        ]
        if let semanticEscalation {
            obj["semanticEscalation"] = semanticEscalation.toJsonObject()
        }
        guard let data = try? JSONSerialization.data(withJSONObject: obj) else {
            throw GuardError.InvalidPolicy(reason: "invalidJsonSyntax")
        }
        return String(decoding: data, as: UTF8.self)
    }
}

/// Mockable session protocol for Swift unit tests without touching raw FFI handles.
public protocol GuardTextSessionProtocol: Actor {
    func evaluate(_ text: String) async throws -> String
    func evaluateReport(_ text: String) async throws -> PackReport
    func redact(_ text: String) async throws -> PackRedactionOutcome
    func submit(_ text: String, onReady: @Sendable (String) async throws -> Void) async throws -> Bool
    func submitReturning<T: Sendable>(
        _ text: String,
        onReady: @Sendable (String) async throws -> T
    ) async throws -> T?
    func close()
}

public extension Limits {
    /// Convenience initializer supplying core defaults for omitted fields.
    init(
        maxInputBytes: UInt32? = nil,
        maxNormalizedBytes: UInt32? = nil,
        maxFindings: UInt32? = nil,
        maxSnapshots: UInt32? = nil,
        maxRetainedBytes: UInt32? = nil,
        maxQueuedJobs: UInt32? = nil,
        deadlineMs: UInt32? = nil
    ) {
        self.init(
            maxInputBytes: maxInputBytes ?? 262_144,
            maxNormalizedBytes: maxNormalizedBytes ?? 1_048_576,
            maxFindings: maxFindings ?? 4_096,
            maxSnapshots: maxSnapshots ?? 8,
            maxRetainedBytes: maxRetainedBytes ?? 1_048_576,
            maxQueuedJobs: maxQueuedJobs ?? 4,
            deadlineMs: deadlineMs ?? 1_000
        )
    }
}

public extension GuardEngine {
    /// Decodes the embedded official pack and detector catalog for this binary.
    func packCatalogModel() throws -> PackCatalog {
        let wire = try packCatalog()
        do {
            return try JSONDecoder().decode(PackCatalog.self, from: Data(wire.utf8))
        } catch {
            throw GuardError.InternalFailure
        }
    }

    /// Creates a managed text session from a typed `PackPolicyBuilder`.
    func textSession(policy: PackPolicyBuilder) throws -> GuardTextSession {
        try textSession(document: try policy.buildJson())
    }
}

internal func actionWire(_ action: Action) -> String {
    switch action {
    case .allow: return "allow"
    case .warn: return "warn"
    case .redact: return "redact"
    case .needsReview: return "needsReview"
    case .block: return "block"
    }
}

internal func unavailableWire(_ unavailable: Unavailable) -> String {
    switch unavailable {
    case .recordWarning: return "recordWarning"
    case .needsReview: return "needsReview"
    case .block: return "block"
    }
}
