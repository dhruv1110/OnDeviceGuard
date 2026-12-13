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
}
