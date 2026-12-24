// Project-authored Direction B streaming holdback middleware for Swift.
// Detection, dynamic holdback windows, and policy decisions remain in Rust.
import Foundation

/// Controls how a prompt is guarded before invoking a streaming LLM call.
public enum GuardPromptMode: Sendable, Equatable {
    /// Fails closed if any rule matches or cannot complete (`!report.canSubmit`).
    case block
    /// Redacts matched findings (`complete/redact`) before invoking the LLM;
    /// holds on `block`, `needsReview`, `warn`, or incomplete coverage.
    case redact
}

/// Incremental or terminal event emitted by `guardStream` and `guardLlmCall`.
/// Never log chunk text or raw reports.
public enum GuardStreamEvent: Sendable, Equatable, CustomStringConvertible {
    /// Confirmed safe or inline-redacted text prefix emitted from the Rust holdback window.
    case chunk(text: String, withheldUtf8: UInt32, emittedUtf8: UInt32, findingsCount: UInt32)
    /// Terminal hold event. Upstream LLM token iteration is canceled automatically.
    case held(report: PackReport, hadPartialOutput: Bool)
    /// Terminal completion event emitted after all buffered holdback bytes are flushed.
    case completed(report: PackReport, hadPartialOutput: Bool)

    public var description: String {
        switch self {
        case let .chunk(_, withheldUtf8, emittedUtf8, findingsCount):
            return "GuardStreamEvent.chunk(withheldUtf8: \(withheldUtf8), emittedUtf8: \(emittedUtf8), findingsCount: \(findingsCount))"
        case let .held(report, hadPartialOutput):
            return "GuardStreamEvent.held(status: \(report.status), action: \(report.action), hadPartialOutput: \(hadPartialOutput))"
        case let .completed(report, hadPartialOutput):
            return "GuardStreamEvent.completed(status: \(report.status), action: \(report.action), hadPartialOutput: \(hadPartialOutput))"
        }
    }
}

public extension StreamConfig {
    /// Convenience initializer supplying core defaults for omitted fields.
    init(
        emitMode: StreamEmitMode = .redactInStream,
        perPushDeadlineMs: UInt32? = nil,
        maxSessionBytes: UInt32? = nil,
        maxHoldbackBytes: UInt32? = nil,
        maxInvisibleRunBytes: UInt32? = nil,
        maxGraphemeBytes: UInt32? = nil,
        unboundedCustomMode: UnboundedCustomMode? = nil
    ) {
        self.init(
            emitMode: emitMode,
            perPushDeadlineMs: perPushDeadlineMs ?? 1_000,
            maxSessionBytes: maxSessionBytes ?? 262_144,
            maxHoldbackBytes: maxHoldbackBytes ?? 73_728,
            maxInvisibleRunBytes: maxInvisibleRunBytes ?? 1_024,
            maxGraphemeBytes: maxGraphemeBytes ?? 256,
            unboundedCustomMode: unboundedCustomMode ?? .reject
        )
    }
}

public extension GuardTextSession {
    /// Opens a low-level Rust-owned `StreamSession` backed by this session's compiled policy.
    func startStream(config: StreamConfig? = nil) throws -> StreamSession {
        let policy = try requirePlan()
        return try underlyingEngine.startStream(policy: policy, config: config)
    }

    /// Wraps any `AsyncSequence` of UTF-8 token strings through the Rust dynamic holdback engine.
    ///
    /// Immediately stops iterating the upstream sequence on `.held` or downstream cancellation,
    /// and always releases native holdback buffers on exit.
    func guardStream<S: AsyncSequence & Sendable>(
        _ tokens: S,
        config: StreamConfig? = nil
    ) -> AsyncThrowingStream<GuardStreamEvent, Error> where S.Element == String {
        AsyncThrowingStream { continuation in
            let task = Task {
                var streamSession: StreamSession?
                do {
                    try Task.checkCancellation()
                    let session = try self.startStream(config: config)
                    streamSession = session
                    defer { session.release() }
                    var emittedAny = false

                    for try await chunk in tokens {
                        try Task.checkCancellation()
                        let step = try session.pushText(chunk: chunk)
                        if step.held {
                            guard let rawJson = step.reportJson else {
                                throw GuardError.InvalidReference
                            }
                            let report = try PackReport.decode(from: rawJson)
                            continuation.yield(.held(
                                report: report,
                                hadPartialOutput: step.hadPartialOutput || emittedAny
                            ))
                            continuation.finish()
                            return
                        }
                        if !step.text.isEmpty {
                            emittedAny = true
                            continuation.yield(.chunk(
                                text: step.text,
                                withheldUtf8: step.withheldUtf8,
                                emittedUtf8: step.emittedUtf8,
                                findingsCount: step.findingsCount
                            ))
                        }
                    }

                    try Task.checkCancellation()
                    let fin = try session.finish()
                    let report = try PackReport.decode(from: fin.reportJson)
                    if fin.held {
                        continuation.yield(.held(
                            report: report,
                            hadPartialOutput: fin.hadPartialOutput || emittedAny
                        ))
                    } else {
                        if !fin.emittedText.isEmpty {
                            emittedAny = true
                            continuation.yield(.chunk(
                                text: fin.emittedText,
                                withheldUtf8: 0,
                                emittedUtf8: 0,
                                findingsCount: UInt32(report.findings.count)
                            ))
                        }
                        continuation.yield(.completed(
                            report: report,
                            hadPartialOutput: fin.hadPartialOutput || emittedAny
                        ))
                    }
                    continuation.finish()
                } catch is CancellationError {
                    _ = streamSession?.cancel()
                    continuation.finish()
                } catch {
                    _ = streamSession?.cancel()
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in
                task.cancel()
            }
        }
    }

    /// Guards an outgoing `prompt` according to `promptMode` and streams the LLM response
    /// through `guardStream`. Never calls `invoke` if the prompt fails the policy check.
    func guardLlmCall<S: AsyncSequence & Sendable>(
        prompt: String,
        promptMode: GuardPromptMode = .redact,
        config: StreamConfig? = nil,
        invoke: @escaping @Sendable (String) -> S
    ) -> AsyncThrowingStream<GuardStreamEvent, Error> where S.Element == String {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    let safePrompt: String
                    switch promptMode {
                    case .block:
                        let report = try await self.evaluateReport(prompt)
                        guard report.canSubmit else {
                            continuation.yield(.held(report: report, hadPartialOutput: false))
                            continuation.finish()
                            return
                        }
                        safePrompt = prompt
                    case .redact:
                        let outcome = try await self.redact(prompt)
                        if outcome.report.canSubmit {
                            safePrompt = prompt
                        } else if let redacted = outcome.redactedText {
                            safePrompt = redacted
                        } else {
                            continuation.yield(.held(report: outcome.report, hadPartialOutput: false))
                            continuation.finish()
                            return
                        }
                    }

                    let stream = self.guardStream(invoke(safePrompt), config: config)
                    for try await event in stream {
                        try Task.checkCancellation()
                        continuation.yield(event)
                    }
                    continuation.finish()
                } catch is CancellationError {
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in
                task.cancel()
            }
        }
    }
}
