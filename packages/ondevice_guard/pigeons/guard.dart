import 'package:pigeon/pigeon.dart';

/// Strongest requested action. Check completion before using any output.
@ConfigurePigeon(
  PigeonOptions(
    dartOut: 'lib/src/guard.g.dart',
    kotlinOut:
        'android/src/main/kotlin/io/github/dhruv1110/ondevice_guard/Guard.g.kt',
    kotlinOptions: KotlinOptions(package: 'io.github.dhruv1110.ondevice_guard'),
    swiftOut: 'ios/ondevice_guard/Sources/ondevice_guard/Guard.g.swift',
  ),
)
enum GuardAction { allow, warn, redact, needsReview, block }

/// Terminal state of a check. Only complete results can authorize a handoff.
enum GuardStatus { complete, incomplete, canceled, failed }

/// Supported legacy detector types. Use a pack for versioned detector IDs.
enum GuardDetector {
  paymentCard,
  iban,
  usSsn,
  githubPat,
  privateKey,
  customRegex,
}

/// Fallback when a rule cannot run. Required failures always hold submission.
enum GuardUnavailable { recordWarning, needsReview, block }

/// How far a rule progressed on the evaluated snapshot.
enum GuardCoverageState { completed, skipped, limitExceeded, failed, canceled }

/// Whether cancellation won the race with the terminal result.
enum GuardCancelAck { requested, alreadyTerminal }

/// Per-engine admission, memory and processing budgets validated at creation.
class GuardLimits {
  GuardLimits({
    required this.maxInputBytes,
    required this.maxNormalizedBytes,
    required this.maxFindings,
    required this.maxSnapshots,
    required this.maxRetainedBytes,
    required this.maxQueuedJobs,
    required this.deadlineMs,
  });

  /// Largest accepted original input in UTF-8 bytes.
  int maxInputBytes;

  /// Byte ceiling for the engine's normalized working view.
  int maxNormalizedBytes;

  /// Maximum number of findings collected in one evaluation.
  int maxFindings;

  /// Maximum retained text allocations for this engine.
  int maxSnapshots;

  /// Combined original byte budget across retained inputs.
  int maxRetainedBytes;

  /// Maximum waiting evaluations before admission reports busy.
  int maxQueuedJobs;

  /// Wall-clock evaluation budget in milliseconds, including queue wait.
  int deadlineMs;
}

/// A legacy detector with its match action, fallback and exact exceptions.
class GuardRule {
  GuardRule({
    required this.id,
    required this.detector,
    required this.required,
    required this.onMatch,
    required this.onUnavailable,
    this.pattern,
    required this.allowlist,
  });

  /// Caller-defined identifier. Keep it free of user data.
  String id;

  /// Detector selected by the rule.
  GuardDetector detector;

  /// Whether an unavailable check prevents a complete result.
  bool required;

  /// Action requested when the detector returns a finding.
  GuardAction onMatch;

  /// Fallback if this check cannot finish.
  GuardUnavailable onUnavailable;

  /// Expression for the custom regex detector only.
  String? pattern;

  /// Exact candidate strings to exclude from this rule.
  List<String> allowlist;
}

/// An ordered legacy rule set validated before use.
class GuardPolicy {
  GuardPolicy({required this.id, required this.version, required this.rules});

  /// Caller-defined identifier. Keep it free of user data.
  String id;

  /// Caller-defined policy revision used to identify the evaluated rules.
  String version;

  /// Ordered detector declarations, validated together by the engine.
  List<GuardRule> rules;
}

/// A half-open range in original text. Contains offsets, never the substring.
class GuardFinding {
  GuardFinding({
    required this.startUtf8,
    required this.endUtf8,
    required this.startUtf16,
    required this.endUtf16,
    required this.detector,
    required this.ruleId,
    required this.category,
    required this.evidence,
  });

  /// Inclusive byte offset in the original UTF-8 text.
  int startUtf8;

  /// Exclusive byte offset in the original UTF-8 text.
  int endUtf8;

  /// Inclusive code unit offset for indexing the original Dart string.
  int startUtf16;

  /// Exclusive code unit offset for indexing the original Dart string.
  int endUtf16;

  /// Detector selected by the rule.
  GuardDetector detector;

  /// Identifier of the rule responsible for this entry.
  String ruleId;

  /// Grouping of the detected content for presentation.
  String category;

  /// Structural match reason, without the matched value.
  String evidence;
}

/// Execution state and processed byte count for one rule.
class GuardCoverage {
  GuardCoverage({
    required this.ruleId,
    required this.detector,
    required this.required,
    required this.state,
    required this.processedUtf8Bytes,
    this.reason,
  });

  /// Identifier of the rule responsible for this entry.
  String ruleId;

  /// Detector selected by the rule.
  GuardDetector detector;

  /// Whether an unavailable check prevents a complete result.
  bool required;

  /// Whether this rule completed, stopped or failed.
  GuardCoverageState state;

  /// Number of original UTF-8 bytes covered by this rule.
  int processedUtf8Bytes;

  /// Optional structural reason for unavailable or partial coverage.
  String? reason;
}

/// Legacy evaluation outcome. A complete status alone cannot authorize sending.
class GuardResult {
  GuardResult({
    required this.evaluationId,
    required this.snapshotId,
    required this.policyId,
    required this.policyVersion,
    required this.status,
    required this.action,
    required this.findings,
    required this.coverage,
    required this.warnings,
    required this.elapsedMicros,
  });

  /// Opaque identifier of this evaluation. Never use as an analytics key.
  String evaluationId;

  /// Opaque identifier binding this result to its original text.
  String snapshotId;

  /// Identifier supplied when defining the evaluated policy.
  String policyId;

  /// Revision of the evaluated policy.
  String policyVersion;

  /// Completion state. Hold input on incomplete, failed or canceled checks.
  GuardStatus status;

  /// Strongest action selected by the policy.
  GuardAction action;

  /// Original ranges reported by matching rules. Ranges can overlap.
  List<GuardFinding> findings;

  /// Per-rule processing outcomes, including unavailable checks.
  List<GuardCoverage> coverage;

  /// Structural warnings that require attention before submission.
  List<String> warnings;

  /// Native evaluation time in microseconds, excluding queue wait.
  int elapsedMicros;
}

/// Features and format support reported by the loaded native core.
class GuardCapabilities {
  GuardCapabilities({
    required this.schemaVersion,
    required this.coreVersion,
    required this.profile,
    required this.detectors,
    required this.ibanCountries,
    required this.models,
    required this.ocr,
    required this.images,
    required this.streaming,
  });

  /// Revision of the native data format.
  int schemaVersion;

  /// Version of the Rust library loaded by the plugin.
  String coreVersion;

  /// Native execution profile reported by the engine.
  String profile;

  /// Legacy detectors available in this build.
  List<GuardDetector> detectors;

  /// Country codes supported by the legacy IBAN validator.
  List<String> ibanCountries;

  /// Whether the core reports model support.
  bool models;

  /// Whether optical character recognition is supported.
  bool ocr;

  /// Whether the engine accepts image inputs.
  bool images;

  /// Whether the native build supports incremental text checks.
  bool streaming;
}

/// A local engine utilization sample. Counts may be sampled at different times.
class GuardDiagnostics {
  GuardDiagnostics({
    required this.schemaVersion,
    required this.coreVersion,
    required this.profile,
    required this.completedEvaluations,
    required this.totalExecutionMicros,
    required this.retainedInputBytes,
    required this.retainedSnapshots,
    required this.closing,
  });

  /// Revision of the native data format.
  int schemaVersion;

  /// Version of the Rust library loaded by the plugin.
  String coreVersion;

  /// Native execution profile reported by the engine.
  String profile;

  /// Dequeued jobs, including cancellations. Use impact metrics for completed checks.
  int completedEvaluations;

  /// Accumulated processing time in microseconds, excluding queue wait.
  int totalExecutionMicros;

  /// Original bytes still retained by the engine.
  int retainedInputBytes;

  /// Original text allocations still held by snapshots or jobs.
  int retainedSnapshots;

  /// Whether the engine has stopped accepting new work.
  bool closing;
}

class GuardCreated {
  GuardCreated({required this.engineId, required this.capabilities});
  String engineId;
  GuardCapabilities capabilities;
}

/// Whether to replace supported matches inline or stop output on a match.
enum GuardStreamEmitMode { redactInStream, holdOnMatch }

/// Handling for patterns without a bounded safe streaming window.
enum GuardUnboundedCustomMode { reject, bufferUntilFinish }

/// Processing location supported by a caller-provided semantic adapter.
enum GuardAdapterProfile { strictLocal, managedServices }

/// Fixed failure codes for semantic checks. Never pass exception text.
enum GuardAdapterFailureReason {
  adapterUnavailable,
  adapterSafetyRefusal,
  adapterTimeout,
  adapterCanceled,
  adapterBusy,
  adapterMemoryLimit,
  adapterPolicyMismatch,
  adapterError,
}

/// Whether the native job accepted a reply before reaching a terminal state.
enum GuardSubmitAck { accepted, alreadyTerminal }

/// Processing and holdback limits for a single incremental text stream.
class GuardStreamConfig {
  GuardStreamConfig({
    required this.emitMode,
    required this.perPushDeadlineMs,
    required this.maxSessionBytes,
    required this.maxHoldbackBytes,
    required this.maxInvisibleRunBytes,
    required this.maxGraphemeBytes,
    required this.unboundedCustomMode,
  });

  /// Inline replacement or hold-on-match behavior.
  GuardStreamEmitMode emitMode;

  /// Time budget in milliseconds for processing each push.
  int perPushDeadlineMs;

  /// Total UTF-8 input budget for one stream.
  int maxSessionBytes;

  /// Maximum pending input bytes before the stream must hold.
  int maxHoldbackBytes;

  /// Bound on consecutive invisible bytes during stream processing.
  int maxInvisibleRunBytes;

  /// Largest permitted grapheme cluster in UTF-8 bytes.
  int maxGraphemeBytes;

  /// Fallback for patterns with no finite streaming width.
  GuardUnboundedCustomMode unboundedCustomMode;
}

/// One push result. Stop reading upstream when the stream is held.
class GuardStreamStep {
  GuardStreamStep({
    required this.held,
    required this.text,
    required this.withheldUtf8,
    required this.emittedUtf8,
    required this.findingsCount,
    required this.hadPartialOutput,
    this.reportJson,
  });

  /// Whether the caller must stop and withhold any remaining input.
  bool held;

  /// Processed output ready for this step, possibly empty.
  String text;

  /// Number of original bytes still pending a safe boundary.
  int withheldUtf8;

  /// Cumulative original byte position advanced by the stream.
  int emittedUtf8;

  /// Cumulative number of confirmed findings.
  int findingsCount;

  /// Whether any output has already been emitted.
  bool hadPartialOutput;

  /// Native report metadata. Contains caller labels and must stay private.
  String? reportJson;
}

/// Terminal stream result. Earlier emitted output cannot be revoked.
class GuardStreamFinal {
  GuardStreamFinal({
    required this.emittedText,
    required this.held,
    required this.hadPartialOutput,
    required this.reportJson,
  });

  /// Final processed suffix. Repeat finish calls return an empty string.
  String emittedText;

  /// Whether the caller must stop and withhold any remaining input.
  bool held;

  /// Whether any output has already been emitted.
  bool hadPartialOutput;

  /// Native report metadata. Contains caller labels and must stay private.
  String reportJson;
}

/// Time-limited adapter input for one job. Never log the text or identifiers.
class GuardEscalationRequest {
  GuardEscalationRequest({
    required this.schemaVersion,
    required this.evaluationId,
    required this.snapshotId,
    required this.requestNonce,
    required this.ruleId,
    required this.inputText,
    required this.requestedCategories,
    required this.deadlineRemainingMs,
    required this.requiredPrivacyProfile,
  });

  /// Revision of the native data format.
  int schemaVersion;

  /// Opaque identifier of this evaluation. Never use as an analytics key.
  String evaluationId;

  /// Opaque identifier binding this result to its original text.
  String snapshotId;

  /// One-use binding between this request and its adapter response.
  String requestNonce;

  /// Identifier of the rule responsible for this entry.
  String ruleId;

  /// Private adapter input after any configured local redaction.
  String inputText;

  /// Categories requiring one verdict each.
  List<String> requestedCategories;

  /// Milliseconds remaining when the request was prepared.
  int deadlineRemainingMs;

  /// Processing location constraint the adapter must satisfy.
  GuardAdapterProfile requiredPrivacyProfile;
}

@HostApi()
abstract class GuardHostApi {
  @async
  GuardCreated createEngine(GuardLimits? limits, bool debugMode);
  @async
  String validatePolicy(String engineId, GuardPolicy policy);
  @async
  String compilePlan(String engineId, String document);
  @async
  String describePlan(String engineId, String policyId);
  @async
  String packCatalog(String engineId);
  @async
  String openWorkflow(
    String engineId,
    String policyId,
    String? candidateId,
    int ttlSeconds,
  );
  @async
  String runWorkflow(
    String engineId,
    String workflowId,
    String operation,
    List<String> inputs,
  );
  @async
  void releaseWorkflow(String engineId, String workflowId);
  @async
  String packReport(String engineId, String jobId);
  @async
  String captureText(String engineId, List<int> utf16);
  @async
  String startText(
    String engineId,
    String snapshotId,
    String policyId,
    bool preview,
  );
  @async
  GuardResult result(String engineId, String jobId);
  @async
  GuardCancelAck cancel(String engineId, String jobId);
  @async
  String readRedactedText(String engineId, String jobId);
  @async
  void releaseSnapshot(String engineId, String snapshotId);
  @async
  void releasePolicy(String engineId, String policyId);
  @async
  void releaseJob(String engineId, String jobId);
  @async
  GuardDiagnostics diagnostics(String engineId);
  @async
  void close(String engineId);
  @async
  String startStream(
    String engineId,
    String policyId,
    GuardStreamConfig? config,
  );
  @async
  GuardStreamStep pushStreamUtf8(
    String engineId,
    String streamId,
    Uint8List bytes,
  );
  @async
  GuardStreamFinal finishStream(String engineId, String streamId);
  @async
  GuardCancelAck cancelStream(String engineId, String streamId);
  @async
  void releaseStream(String engineId, String streamId);
  @async
  void setMaxPendingEscalations(String engineId, int maxPending);
  @async
  GuardEscalationRequest? awaitEscalation(
    String engineId,
    String jobId,
    GuardAdapterProfile adapterProfile,
  );
  @async
  GuardSubmitAck submitEscalationVerdictJson(
    String engineId,
    String jobId,
    String verdictJson,
  );
  @async
  GuardSubmitAck failEscalation(
    String engineId,
    String jobId,
    String requestNonce,
    GuardAdapterFailureReason reason,
  );
  @async
  String exportDiagnosticsBundle(String engineId);
  @async
  String exportImpactMetrics(String engineId);
  @async
  String normalizeLexiconTerm(String term, bool foldObfuscation);
}
