part of '../ondevice_guard.dart';

/// Builds a [GuardLimits] instance with core defaults for any omitted field.
GuardLimits guardLimits({
  int maxInputBytes = 262144,
  int maxNormalizedBytes = 1048576,
  int maxFindings = 4096,
  int maxSnapshots = 8,
  int maxRetainedBytes = 1048576,
  int maxQueuedJobs = 4,
  int deadlineMs = 1000,
}) => GuardLimits(
  maxInputBytes: maxInputBytes,
  maxNormalizedBytes: maxNormalizedBytes,
  maxFindings: maxFindings,
  maxSnapshots: maxSnapshots,
  maxRetainedBytes: maxRetainedBytes,
  maxQueuedJobs: maxQueuedJobs,
  deadlineMs: deadlineMs,
);

/// Convenience `copyWith` for Pigeon-generated [GuardLimits].
extension GuardLimitsCopy on GuardLimits {
  /// Copies all limits, replacing only the supplied budgets.
  GuardLimits copyWith({
    int? maxInputBytes,
    int? maxNormalizedBytes,
    int? maxFindings,
    int? maxSnapshots,
    int? maxRetainedBytes,
    int? maxQueuedJobs,
    int? deadlineMs,
  }) => GuardLimits(
    maxInputBytes: maxInputBytes ?? this.maxInputBytes,
    maxNormalizedBytes: maxNormalizedBytes ?? this.maxNormalizedBytes,
    maxFindings: maxFindings ?? this.maxFindings,
    maxSnapshots: maxSnapshots ?? this.maxSnapshots,
    maxRetainedBytes: maxRetainedBytes ?? this.maxRetainedBytes,
    maxQueuedJobs: maxQueuedJobs ?? this.maxQueuedJobs,
    deadlineMs: deadlineMs ?? this.deadlineMs,
  );
}

GuardLimits? _cloneLimits(GuardLimits? limits) => limits?.copyWith();

/// Boundary matching mode for `termList@v1` lexicon rules.
enum GuardLexiconMatchMode { wholeWord, substring }

/// A rule is only a declaration. Rust validates it and makes every decision.
final class GuardPackRule {
  /// Declares a detector and the requested match and failure actions.
  GuardPackRule({
    required String id,
    required String detector,
    required GuardAction onMatch,
    bool requiredCoverage = true,
    GuardUnavailable onUnavailable = GuardUnavailable.needsReview,
    List<String> allowlist = const [],
    String? pattern,
    List<String> terms = const [],
    GuardLexiconMatchMode? matchMode,
    bool? foldObfuscation,
  }) : _value = Map<String, Object>.unmodifiable({
         'id': id,
         'detector': detector,
         'onMatch': onMatch.name,
         'required': requiredCoverage,
         'onUnavailable': onUnavailable.name,
         'allowlist': List<String>.unmodifiable(allowlist),
         'pattern': ?pattern,
         if (terms.isNotEmpty) 'terms': List<String>.unmodifiable(terms),
         if (matchMode != null) 'matchMode': matchMode.name,
         'foldObfuscation': ?foldObfuscation,
       });

  /// Declares a required regular expression validated by Rust.
  GuardPackRule.customRegex({
    required String id,
    required String pattern,
    required GuardAction onMatch,
    List<String> allowlist = const [],
  }) : this(
         id: id,
         detector: GuardDetectors.customRegexV1,
         pattern: pattern,
         onMatch: onMatch,
         allowlist: allowlist,
       );

  /// Declares a bounded multilingual Aho-Corasick lexicon rule (`termList@v1`).
  GuardPackRule.termList({
    required String id,
    required List<String> terms,
    required GuardAction onMatch,
    bool requiredCoverage = true,
    GuardUnavailable onUnavailable = GuardUnavailable.needsReview,
    GuardLexiconMatchMode matchMode = GuardLexiconMatchMode.wholeWord,
    bool foldObfuscation = true,
    List<String> allowlist = const [],
  }) : this(
         id: id,
         detector: GuardDetectors.termListV1,
         onMatch: onMatch,
         requiredCoverage: requiredCoverage,
         onUnavailable: onUnavailable,
         terms: terms,
         matchMode: matchMode,
         foldObfuscation: foldObfuscation,
         allowlist: allowlist,
       );

  final Map<String, Object> _value;

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is GuardPackRule &&
          _value['id'] == other._value['id'] &&
          _value['detector'] == other._value['detector'] &&
          _value['onMatch'] == other._value['onMatch'] &&
          _value['required'] == other._value['required'] &&
          _value['onUnavailable'] == other._value['onUnavailable'] &&
          _value['pattern'] == other._value['pattern'] &&
          _value['matchMode'] == other._value['matchMode'] &&
          _value['foldObfuscation'] == other._value['foldObfuscation'] &&
          listEquals(
            _value['terms'] as List<String>?,
            other._value['terms'] as List<String>?,
          ) &&
          listEquals(
            _value['allowlist'] as List<String>,
            other._value['allowlist'] as List<String>,
          );

  @override
  int get hashCode => Object.hash(
    _value['id'],
    _value['detector'],
    _value['onMatch'],
    _value['required'],
    _value['onUnavailable'],
    _value['pattern'],
    _value['matchMode'],
    _value['foldObfuscation'],
    _value['terms'] == null
        ? null
        : Object.hashAll(_value['terms'] as List<String>),
    Object.hashAll(_value['allowlist'] as List<String>),
  );
}

/// Pinned official reference or a local data-only definition.
final class GuardPack {
  /// References an exact pack revision from the native catalog.
  const GuardPack.ref(this.id) : _includes = const [], _rules = null;

  /// Declares an application-owned group of rules and included packs.
  GuardPack.define({
    required String id,
    required int version,
    List<GuardPack> includes = const [],
    List<GuardPackRule> rules = const [],
  }) : id = '$id@v$version',
       _includes = List.unmodifiable(includes),
       _rules = List.unmodifiable(rules);

  /// Pack identifier including its pinned revision.
  final String id;
  final List<GuardPack> _includes;
  final List<GuardPackRule>? _rules;

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is GuardPack &&
          id == other.id &&
          listEquals(_includes, other._includes) &&
          listEquals(_rules, other._rules);

  @override
  int get hashCode => Object.hash(
    id,
    Object.hashAll(_includes),
    _rules == null ? null : Object.hashAll(_rules),
  );
}

/// Immutable, composable v2/v3 policy. Keep the document private.
final class GuardPlan {
  /// Combines packs under a policy name and revision for native validation.
  GuardPlan.compose(
    List<GuardPack> packs, {
    this.id = 'default',
    this.version = '1',
    this.semanticEscalation,
  }) : _packs = List.unmodifiable(packs),
       _excluded = const [],
       _changes = const [];

  GuardPlan._(
    GuardPlan base, {
    List<GuardPack>? packs,
    List<String>? exclude,
    List<Map<String, String>>? overrides,
    GuardSemanticEscalationRule? semanticEscalation,
    bool replaceSemanticEscalation = false,
  }) : id = base.id,
       version = base.version,
       _packs = List.unmodifiable(packs ?? base._packs),
       _excluded = List.unmodifiable(exclude ?? base._excluded),
       _changes = List.unmodifiable(overrides ?? base._changes),
       semanticEscalation = replaceSemanticEscalation
           ? semanticEscalation
           : base.semanticEscalation;

  /// Caller-defined policy identifier used in reports.
  final String id;

  /// Caller-defined policy revision used to identify the evaluated rules.
  final String version;
  final List<GuardPack> _packs;
  final List<String> _excluded;
  final List<Map<String, String>> _changes;

  /// Optional full-document evaluation requiring an adapter.
  final GuardSemanticEscalationRule? semanticEscalation;

  /// True when this plan includes a `schemaVersion: 3` semantic escalation rule.
  bool get hasSemanticEscalation => semanticEscalation != null;

  /// Adds an explicit pack to a copy of this plan.
  GuardPlan include(GuardPack pack) =>
      GuardPlan._(this, packs: [..._packs, pack]);

  /// Returns a plan excluding the named detector where permitted.
  GuardPlan exclude(String detector) =>
      GuardPlan._(this, exclude: [..._excluded, detector]);

  /// Returns a copy with the supplied semantic check.
  GuardPlan withSemanticEscalation(GuardSemanticEscalationRule rule) =>
      GuardPlan._(
        this,
        semanticEscalation: rule,
        replaceSemanticEscalation: true,
      );

  /// Returns a plan with the requested detector overrides.
  GuardPlan configure(
    String detector, {
    GuardAction? onMatch,
    GuardUnavailable? onUnavailable,
  }) => GuardPlan._(
    this,
    overrides: [
      ..._changes,
      Map<String, String>.unmodifiable({
        'detector': detector,
        if (onMatch != null) 'onMatch': onMatch.name,
        if (onUnavailable != null) 'onUnavailable': onUnavailable.name,
      }),
    ],
  );

  /// Encodes the policy for local compilation. May contain private caller rules.
  String document({List<GuardPack> mandatory = const []}) {
    final definitions = <String, Map<String, Object>>{};
    final visited = <GuardPack>{};
    void collect(GuardPack pack, int depth) {
      if (!visited.add(pack)) return;
      if (depth > 16 || visited.length > 256) {
        throw const GuardException(
          GuardErrorCode.resourceLimit,
          reason: 'policyPackCountQuota',
        );
      }
      final rules = pack._rules;
      if (rules == null) return;
      final definition = <String, Object>{
        'id': pack.id,
        'includes': pack._includes.map((p) => p.id).toList(),
        'rules': rules.map((r) => r._value).toList(),
      };
      if (definitions.containsKey(pack.id) &&
          jsonEncode(definitions[pack.id]) != jsonEncode(definition)) {
        throw const GuardException(
          GuardErrorCode.invalidPolicy,
          reason: 'duplicatePackDefinition',
        );
      }
      definitions[pack.id] = definition;
      for (final dep in pack._includes) {
        collect(dep, depth + 1);
      }
    }

    for (final pack in [...mandatory, ..._packs]) {
      collect(pack, 0);
    }
    final value = jsonEncode({
      'schemaVersion': semanticEscalation != null ? 3 : 2,
      'id': id,
      'version': version,
      'packs': _packs.map((p) => p.id).toList(),
      'mandatory': mandatory.map((p) => p.id).toList(),
      'definitions': definitions.values.toList(),
      'exclude': _excluded,
      'overrides': _changes,
      if (semanticEscalation != null)
        'semanticEscalation': semanticEscalation!._toJson(),
    });
    if (value.length > 524288 || utf8.encode(value).length > 524288) {
      throw const GuardException(
        GuardErrorCode.resourceLimit,
        reason: 'policyDocumentTooLarge',
      );
    }
    return value;
  }

  @override
  bool operator ==(Object other) {
    if (identical(this, other)) return true;
    if (other is! GuardPlan ||
        id != other.id ||
        version != other.version ||
        !listEquals(_packs, other._packs) ||
        !listEquals(_excluded, other._excluded) ||
        semanticEscalation != other.semanticEscalation ||
        _changes.length != other._changes.length) {
      return false;
    }
    for (var i = 0; i < _changes.length; i++) {
      if (!mapEquals(_changes[i], other._changes[i])) return false;
    }
    return true;
  }

  @override
  int get hashCode => Object.hash(
    id,
    version,
    Object.hashAll(_packs),
    Object.hashAll(_excluded),
    Object.hashAll(
      _changes.map(
        (m) => Object.hash(m['detector'], m['onMatch'], m['onUnavailable']),
      ),
    ),
    semanticEscalation,
  );
}

/// Factories for versioned plans. Inspect their coverage before deployment.
abstract final class GuardPolicies {
  /// Applies severity-specific actions to selected English terms.
  static GuardPlan chatSafety() =>
      GuardPlan.compose([GuardPacks.preset.chatSafety.v1]);

  /// Combines contact checks and multilingual starter lists for further review.
  static GuardPlan childSafety() =>
      GuardPlan.compose([GuardPacks.preset.childSafety.v1]);

  /// Combines contact, financial, identity and credential checks.
  static GuardPlan enterprisePrivacy() =>
      GuardPlan.compose([GuardPacks.preset.enterprisePrivacy.v1]);

  /// Checks supported identifiers without interpreting clinical records.
  static GuardPlan healthcarePrivacy() =>
      GuardPlan.compose([GuardPacks.preset.healthcarePrivacy.v1]);

  /// Checks selected secrets, personal identifiers and instruction override phrases.
  static GuardPlan aiPromptProtection() =>
      GuardPlan.compose([GuardPacks.preset.aiPromptProtection.v1]);

  /// Checks supported credential shapes and labeled secrets.
  static GuardPlan developerSecrets() =>
      GuardPlan.compose([GuardPacks.preset.developerSecrets.v1]);

  /// Checks supported contacts and secrets before the caller constructs a log.
  static GuardPlan safeLogging() =>
      GuardPlan.compose([GuardPacks.preset.safeLogging.v1]);

  /// Checks selected payment and identity formats.
  static GuardPlan financialPrivacy() =>
      GuardPlan.compose([GuardPacks.preset.financialPrivacy.v1]);

  /// Checks supported payment identifiers, US SSNs and selected credentials.
  static GuardPlan baselineV1() =>
      GuardPlan.compose([GuardPacks.baseline.supportedPiiAndSecrets.v1]);

  /// Selects revision one of the extended privacy pack.
  static GuardPlan extendedPrivacyV1() =>
      GuardPlan.compose([GuardPacks.privacy.extended.v1]);
}

/// When a field requests checks. Previews cannot approve a later submission.
enum GuardTrigger { onSubmit, onBlur, live, manual, onBlurAndSubmit }

/// Immutable, value-comparable policy configuration shared by [GuardService]
/// and [GuardScope]. Contains no closures so inline construction in `build()`
/// does not tear down and recreate the native engine.
final class GuardConfig {
  /// Configures the default plan, named profiles and mandatory checks.
  GuardConfig({
    GuardPlan? defaultPolicy,
    this.trigger = GuardTrigger.onSubmit,
    this.debounce = const Duration(milliseconds: 400),
    Map<String, GuardPlan> profiles = const {},
    List<GuardPack> mandatoryPacks = const [],
  }) : defaultPolicy = defaultPolicy ?? GuardPolicies.baselineV1(),
       profiles = Map.unmodifiable(profiles),
       mandatoryPacks = List.unmodifiable(mandatoryPacks);

  /// Plan used when no profile is supplied.
  final GuardPlan defaultPolicy;

  /// Named plans selectable by individual fields or calls.
  final Map<String, GuardPlan> profiles;

  /// Checks appended to every selected service plan.
  final List<GuardPack> mandatoryPacks;

  /// When to request validation or a preview for this field or scope.
  final GuardTrigger trigger;

  /// Quiet interval before a live preview starts after editing.
  final Duration debounce;

  GuardPlan _resolve(String? profile, List<GuardPack> add) {
    final plan = profile == null ? defaultPolicy : profiles[profile];
    if (plan == null) {
      throw const GuardException(
        GuardErrorCode.invalidPolicy,
        reason: 'unknownProfile',
      );
    }
    return add.fold<GuardPlan>(plan, (p, item) => p.include(item));
  }

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is GuardConfig &&
          defaultPolicy == other.defaultPolicy &&
          trigger == other.trigger &&
          debounce == other.debounce &&
          mapEquals(profiles, other.profiles) &&
          listEquals(mandatoryPacks, other.mandatoryPacks);

  @override
  int get hashCode => Object.hash(
    defaultPolicy,
    trigger,
    debounce,
    Object.hashAllUnordered(
      profiles.entries.map((e) => Object.hash(e.key, e.value)),
    ),
    Object.hashAll(mandatoryPacks),
  );
}

/// Typed candidate finding in a v2 [GuardReport].
/// Policy/rule labels are private; `toString()` is strictly content-free.
final class GuardPackFinding {
  /// Describes one original span using byte and code-unit offsets.
  const GuardPackFinding({
    required this.startUtf8,
    required this.endUtf8,
    required this.startUtf16,
    required this.endUtf16,
    required this.detector,
    required this.ruleId,
    required this.category,
    required this.evidence,
  });

  factory GuardPackFinding._fromJson(Map<String, dynamic> row) =>
      GuardPackFinding(
        startUtf8: (row['startUtf8'] as num).toInt(),
        endUtf8: (row['endUtf8'] as num).toInt(),
        startUtf16: (row['startUtf16'] as num).toInt(),
        endUtf16: (row['endUtf16'] as num).toInt(),
        detector: row['detector'] as String,
        ruleId: row['ruleId'] as String,
        category: row['category'] as String,
        evidence: row['evidence'] as String,
      );

  /// Inclusive byte offset in the original UTF-8 text.
  final int startUtf8;

  /// Exclusive byte offset in the original UTF-8 text.
  final int endUtf8;

  /// Inclusive code unit offset for indexing the original Dart string.
  final int startUtf16;

  /// Exclusive code unit offset for indexing the original Dart string.
  final int endUtf16;

  /// Detector selected by the rule.
  final String detector;

  /// Identifier of the rule responsible for this entry.
  final String ruleId;

  /// Grouping of the detected content for presentation.
  final String category;

  /// Structural match reason, without the matched value.
  final String evidence;

  @override
  String toString() =>
      'GuardPackFinding(category: $category, evidence: $evidence)';

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is GuardPackFinding &&
          startUtf8 == other.startUtf8 &&
          endUtf8 == other.endUtf8 &&
          startUtf16 == other.startUtf16 &&
          endUtf16 == other.endUtf16 &&
          detector == other.detector &&
          ruleId == other.ruleId &&
          category == other.category &&
          evidence == other.evidence;

  @override
  int get hashCode => Object.hash(
    startUtf8,
    endUtf8,
    startUtf16,
    endUtf16,
    detector,
    ruleId,
    category,
    evidence,
  );
}

/// Typed per-rule coverage row in a v2 [GuardReport].
final class GuardPackCoverage {
  /// Describes how a compiled rule processed the original input.
  const GuardPackCoverage({
    required this.ruleId,
    required this.detector,
    required this.required,
    required this.state,
    required this.processedUtf8Bytes,
    this.reason,
  });

  factory GuardPackCoverage._fromJson(Map<String, dynamic> row) =>
      GuardPackCoverage(
        ruleId: row['ruleId'] as String,
        detector: row['detector'] as String,
        required: row['required'] as bool,
        state: GuardCoverageState.values.byName(row['state'] as String),
        processedUtf8Bytes: (row['processedUtf8Bytes'] as num).toInt(),
        reason: row['reason'] as String?,
      );

  /// Identifier of the rule responsible for this entry.
  final String ruleId;

  /// Detector selected by the rule.
  final String detector;

  /// Whether an unavailable check prevents a complete result.
  final bool required;

  /// Whether this rule completed, stopped or failed.
  final GuardCoverageState state;

  /// Number of original UTF-8 bytes covered by this rule.
  final int processedUtf8Bytes;

  /// Optional structural reason for unavailable or partial coverage.
  final String? reason;

  @override
  String toString() =>
      'GuardPackCoverage(state: ${state.name}, required: $required)';

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is GuardPackCoverage &&
          ruleId == other.ruleId &&
          detector == other.detector &&
          required == other.required &&
          state == other.state &&
          processedUtf8Bytes == other.processedUtf8Bytes &&
          reason == other.reason;

  @override
  int get hashCode => Object.hash(
    ruleId,
    detector,
    required,
    state,
    processedUtf8Bytes,
    reason,
  );
}

/// Local, content-free evaluation timing/outcome summary for in-process
/// observability. Do not attach user/session IDs or ship per-event summaries
/// to remote analytics backends.
final class GuardEvaluationMetrics {
  /// Builds an in-process summary without text, labels or identifiers.
  const GuardEvaluationMetrics({
    required this.status,
    required this.action,
    required this.elapsedMicros,
    required this.queueWaitMicros,
    required this.findingCount,
    required this.warningCount,
  });

  /// Completion state. Hold input on incomplete, failed or canceled checks.
  final GuardStatus status;

  /// Strongest action selected by the policy.
  final GuardAction action;

  /// Native evaluation time in microseconds, excluding queue wait.
  final int elapsedMicros;

  /// Time spent waiting for native execution in microseconds.
  final int queueWaitMicros;

  /// Number of matching rule ranges, including overlaps.
  final int findingCount;

  /// Number of processing warnings attached to this report.
  final int warningCount;

  @override
  String toString() =>
      'GuardEvaluationMetrics(status: ${status.name}, action: ${action.name}, '
      'elapsedMicros: $elapsedMicros, queueWaitMicros: $queueWaitMicros, '
      'findingCount: $findingCount, warningCount: $warningCount)';
}

/// An immutable, local v2 decision. Never log raw reports, findings or caller labels.
final class GuardReport {
  GuardReport._({
    required this.status,
    required this.action,
    required this.canSubmit,
    required this.evaluationId,
    required this.snapshotId,
    required this.policyId,
    required this.policyVersion,
    required this.packs,
    required this.findings,
    required this.coverage,
    required this.warnings,
    required this.elapsedMicros,
    required this.queueWaitMicros,
    this.escalationMicros = 0,
  });

  @internal
  factory GuardReport.internalFake({
    required String evaluationId,
    required String snapshotId,
    required String policyId,
    required String policyVersion,
    required GuardStatus status,
    required GuardAction action,
    required bool canSubmit,
    required List<String> packs,
    required List<GuardPackFinding> findings,
    required List<GuardPackCoverage> coverage,
    required List<String> warnings,
    required int elapsedMicros,
    required int queueWaitMicros,
    int escalationMicros = 0,
  }) {
    if (kReleaseMode) {
      throw UnsupportedError(
        'GuardReport.internalFake is disabled in release.',
      );
    }
    return GuardReport._(
      status: status,
      action: action,
      canSubmit: canSubmit,
      evaluationId: evaluationId,
      snapshotId: snapshotId,
      policyId: policyId,
      policyVersion: policyVersion,
      packs: List<String>.unmodifiable(packs),
      findings: List<GuardPackFinding>.unmodifiable(findings),
      coverage: List<GuardPackCoverage>.unmodifiable(coverage),
      warnings: List<String>.unmodifiable(warnings),
      elapsedMicros: elapsedMicros,
      queueWaitMicros: queueWaitMicros,
      escalationMicros: escalationMicros,
    );
  }

  /// Completion state. Hold input on incomplete, failed or canceled checks.
  final GuardStatus status;

  /// Strongest action selected by the policy.
  final GuardAction action;

  /// Opaque identifier of this evaluation. Never use as an analytics key.
  final String evaluationId;

  /// Opaque identifier binding this result to its original text.
  final String snapshotId;

  /// Identifier supplied when defining the evaluated policy.
  final String policyId;

  /// Revision of the evaluated policy.
  final String policyVersion;

  /// Whether the original snapshot passed every submission condition.
  final bool canSubmit;

  /// Resolved pack revisions used by this evaluation.
  final List<String> packs;

  /// Structural warnings that require attention before submission.
  final List<String> warnings;

  /// Original ranges reported by matching rules. Ranges can overlap.
  final List<GuardPackFinding> findings;

  /// Per-rule processing outcomes, including unavailable checks.
  final List<GuardPackCoverage> coverage;

  /// Native evaluation time in microseconds, excluding queue wait.
  final int elapsedMicros;

  /// Time spent waiting for native execution in microseconds.
  final int queueWaitMicros;

  /// Time spent awaiting semantic processing in microseconds.
  final int escalationMicros;

  /// Fixed SDK categories matched in this report (content-free, no caller rule IDs).
  Set<String> get matchedCategories =>
      Set<String>.unmodifiable({for (final f in findings) f.category});

  /// Returns a strictly content-free map safe for structured host logging (PRD FR-2).
  /// Excludes matched text, caller policy/rule labels, and raw findings.
  Map<String, Object?> toSafeLogMap() => Map<String, Object?>.unmodifiable({
    'evaluationId': evaluationId,
    'status': status.name,
    'action': action.name,
    'canSubmit': canSubmit,
    'findingCount': findings.length,
    'warningCount': warnings.length,
    'matchedCategories': (matchedCategories.toList()..sort()),
    'elapsedMicros': elapsedMicros,
    'queueWaitMicros': queueWaitMicros,
    'escalationMicros': escalationMicros,
  });

  GuardEvaluationMetrics _metrics() => GuardEvaluationMetrics(
    status: status,
    action: action,
    elapsedMicros: elapsedMicros,
    queueWaitMicros: queueWaitMicros,
    findingCount: findings.length,
    warningCount: warnings.length,
  );

  @override
  String toString() =>
      'GuardReport(status: ${status.name}, action: ${action.name}, '
      'canSubmit: $canSubmit, findings: ${findings.length})';

  static GuardReport _decode(String wire, String job, String snapshot) {
    try {
      final data = jsonDecode(wire) as Map<String, dynamic>;
      final status = GuardStatus.values.byName(data['status'] as String);
      final action = GuardAction.values.byName(data['action'] as String);
      final canSubmit = data['canSubmit'] == true;
      final findings = List<GuardPackFinding>.unmodifiable(
        (data['findings'] as List).map(
          (row) => GuardPackFinding._fromJson(row as Map<String, dynamic>),
        ),
      );
      final coverage = List<GuardPackCoverage>.unmodifiable(
        (data['coverage'] as List).map(
          (row) => GuardPackCoverage._fromJson(row as Map<String, dynamic>),
        ),
      );
      final warnings = List<String>.unmodifiable(
        (data['warnings'] as List).cast<String>(),
      );
      final packs = List<String>.unmodifiable(
        (data['packs'] as List).cast<String>(),
      );
      final r = GuardReport._(
        status: status,
        action: action,
        canSubmit: canSubmit,
        evaluationId: data['evaluationId'] as String,
        snapshotId: data['snapshotId'] as String,
        policyId: (data['policyId'] as String?) ?? '',
        policyVersion: (data['policyVersion'] as String?) ?? '',
        packs: packs,
        findings: findings,
        coverage: coverage,
        warnings: warnings,
        elapsedMicros: ((data['elapsedMicros'] as num?) ?? 0).toInt(),
        queueWaitMicros: ((data['queueWaitMicros'] as num?) ?? 0).toInt(),
        escalationMicros: ((data['escalationMicros'] as num?) ?? 0).toInt(),
      );
      if (data['schemaVersion'] == 2 &&
          r.evaluationId == job &&
          r.snapshotId == snapshot &&
          (!r.canSubmit ||
              (r.status == GuardStatus.complete &&
                  r.action == GuardAction.allow &&
                  r.warnings.isEmpty &&
                  r.findings.isEmpty &&
                  r.coverage.isNotEmpty &&
                  r.coverage.every(
                    (row) => row.state == GuardCoverageState.completed,
                  )))) {
        return r;
      }
    } catch (_) {
      /* Discard all untrusted payload details. */
    }
    throw const GuardException(GuardErrorCode.invalidReference);
  }
}

/// Outcome of a managed v2 redaction call.
/// [redactedText] is guaranteed non-null strictly when
/// `report.status == GuardStatus.complete && report.action == GuardAction.redact`.
final class GuardRedactionResult {
  GuardRedactionResult._({required this.report, required this.redactedText}) {
    final shouldHaveArtifact =
        report.status == GuardStatus.complete &&
        report.action == GuardAction.redact;
    if ((redactedText != null) != shouldHaveArtifact) {
      throw const GuardException(GuardErrorCode.invalidReference);
    }
  }

  /// Creates a validated result; rejects inconsistent artifact presence.
  factory GuardRedactionResult.validated({
    required GuardReport report,
    required String? redactedText,
  }) => GuardRedactionResult._(report: report, redactedText: redactedText);

  /// Outcome for the exact snapshot used to build the transformed copy.
  final GuardReport report;

  /// Transformed copy available only for a complete redact decision.
  final String? redactedText;

  @override
  String toString() =>
      'GuardRedactionResult(status: ${report.status.name}, '
      'action: ${report.action.name}, '
      'hasRedactedText: ${redactedText != null})';
}
