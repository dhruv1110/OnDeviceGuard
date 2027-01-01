import 'package:pigeon/pigeon.dart';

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

enum GuardStatus { complete, incomplete, canceled, failed }

enum GuardDetector {
  paymentCard,
  iban,
  usSsn,
  githubPat,
  privateKey,
  customRegex,
}

enum GuardUnavailable { recordWarning, needsReview, block }

enum GuardCoverageState { completed, skipped, limitExceeded, failed, canceled }

enum GuardCancelAck { requested, alreadyTerminal }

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
  int maxInputBytes;
  int maxNormalizedBytes;
  int maxFindings;
  int maxSnapshots;
  int maxRetainedBytes;
  int maxQueuedJobs;
  int deadlineMs;
}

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
  String id;
  GuardDetector detector;
  bool required;
  GuardAction onMatch;
  GuardUnavailable onUnavailable;
  String? pattern;
  List<String> allowlist;
}

class GuardPolicy {
  GuardPolicy({required this.id, required this.version, required this.rules});
  String id;
  String version;
  List<GuardRule> rules;
}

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
  int startUtf8;
  int endUtf8;
  int startUtf16;
  int endUtf16;
  GuardDetector detector;
  String ruleId;
  String category;
  String evidence;
}

class GuardCoverage {
  GuardCoverage({
    required this.ruleId,
    required this.detector,
    required this.required,
    required this.state,
    required this.processedUtf8Bytes,
    this.reason,
  });
  String ruleId;
  GuardDetector detector;
  bool required;
  GuardCoverageState state;
  int processedUtf8Bytes;
  String? reason;
}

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
  String evaluationId;
  String snapshotId;
  String policyId;
  String policyVersion;
  GuardStatus status;
  GuardAction action;
  List<GuardFinding> findings;
  List<GuardCoverage> coverage;
  List<String> warnings;
  int elapsedMicros;
}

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
  int schemaVersion;
  String coreVersion;
  String profile;
  List<GuardDetector> detectors;
  List<String> ibanCountries;
  bool models;
  bool ocr;
  bool images;
  bool streaming;
}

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
  int schemaVersion;
  String coreVersion;
  String profile;
  int completedEvaluations;
  int totalExecutionMicros;
  int retainedInputBytes;
  int retainedSnapshots;
  bool closing;
}

class GuardCreated {
  GuardCreated({required this.engineId, required this.capabilities});
  String engineId;
  GuardCapabilities capabilities;
}

enum GuardStreamEmitMode { redactInStream, holdOnMatch }

enum GuardUnboundedCustomMode { reject, bufferUntilFinish }

enum GuardAdapterProfile { strictLocal, managedServices }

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

enum GuardSubmitAck { accepted, alreadyTerminal }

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
  GuardStreamEmitMode emitMode;
  int perPushDeadlineMs;
  int maxSessionBytes;
  int maxHoldbackBytes;
  int maxInvisibleRunBytes;
  int maxGraphemeBytes;
  GuardUnboundedCustomMode unboundedCustomMode;
}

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
  bool held;
  String text;
  int withheldUtf8;
  int emittedUtf8;
  int findingsCount;
  bool hadPartialOutput;
  String? reportJson;
}

class GuardStreamFinal {
  GuardStreamFinal({
    required this.emittedText,
    required this.held,
    required this.hadPartialOutput,
    required this.reportJson,
  });
  String emittedText;
  bool held;
  bool hadPartialOutput;
  String reportJson;
}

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
  int schemaVersion;
  String evaluationId;
  String snapshotId;
  String requestNonce;
  String ruleId;
  String inputText;
  List<String> requestedCategories;
  int deadlineRemainingMs;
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
  String startText(String engineId, String snapshotId, String policyId);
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
  String normalizeLexiconTerm(String term, bool foldObfuscation);
}
