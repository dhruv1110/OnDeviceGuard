part of '../ondevice_guard.dart';

/// Closed vocabulary of semantic categories supported by local LLM escalation (`schemaVersion: 3`).
enum GuardSemanticCategory {
  promptInjection,
  harassment,
  hateSpeech,
  selfHarm,
  sexualExplicit,
  clinicalContext,
  profanity,
  threat,
  selfHarmEncouragement,
  selfHarmDisclosure,
}

/// Controls how a policy reacts when an OS/local LLM harness triggers its own
/// built-in safety refusal rather than returning a structured verdict.
enum GuardSafetyRefusalBehavior { needsReview, block, useOnUnavailable }

/// Overrides the shared threshold and action for one semantic category.
typedef GuardCategoryPolicy = ({
  GuardSemanticCategory category,
  GuardAction onMatch,
  double threshold,
});

/// Policy configuration for an optional Phase-2 local LLM semantic escalation rule.
final class GuardSemanticEscalationRule {
  /// Sets required categories, processing limits and fallback behavior.
  GuardSemanticEscalationRule({
    required this.id,
    required List<GuardSemanticCategory> categories,
    List<GuardCategoryPolicy> categoryPolicies = const [],
    this.requiredCoverage = true,
    this.onMatch = GuardAction.block,
    this.onUnavailable = GuardUnavailable.needsReview,
    this.onSafetyRefusal = GuardSafetyRefusalBehavior.needsReview,
    this.threshold = 0.5,
    this.compactModelJson,
    this.preRedactTier0 = true,
    this.maxInputBytes = 8192,
    this.timeoutMs = 3000,
    this.privacyProfile = GuardAdapterProfile.strictLocal,
  }) : categoryPolicies = List.unmodifiable(categoryPolicies),
       categories = List<GuardSemanticCategory>.unmodifiable(categories);

  /// Per-category overrides for the shared threshold and action.
  final List<GuardCategoryPolicy> categoryPolicies;

  /// Caller-defined identifier. Keep it free of user data.
  final String id;

  /// Categories that the adapter must evaluate.
  final List<GuardSemanticCategory> categories;

  /// Whether unavailable semantic processing makes the check incomplete.
  final bool requiredCoverage;

  /// Action requested when the detector returns a finding.
  final GuardAction onMatch;

  /// Fallback if this check cannot finish.
  final GuardUnavailable onUnavailable;

  /// Policy applied when an adapter declines for safety reasons.
  final GuardSafetyRefusalBehavior onSafetyRefusal;

  /// Optional local model from the offline trainer. Rust validates it at compilation.
  final String? compactModelJson;

  /// Default score at which a category is flagged.
  final double threshold;

  /// Whether to replace deterministic matches before adapter processing.
  final bool preRedactTier0;

  /// Maximum UTF-8 bytes allowed for adapter input.
  final int maxInputBytes;

  /// Maximum time to await an adapter reply in milliseconds.
  final int timeoutMs;

  /// Permitted adapter processing location.
  final GuardAdapterProfile privacyProfile;

  Map<String, Object> _toJson() => {
    'id': id,
    'categories': categories.map((c) => c.name).toList(),
    if (categoryPolicies.isNotEmpty)
      'categoryPolicies': [
        for (final p in categoryPolicies)
          {
            'category': p.category.name,
            'onMatch': p.onMatch.name,
            'threshold': p.threshold,
          },
      ],
    'required': requiredCoverage,
    'onMatch': onMatch.name,
    'onUnavailable': onUnavailable.name,
    'onSafetyRefusal': onSafetyRefusal.name,
    'threshold': threshold,
    if (compactModelJson != null)
      'trigger': {'type': 'compactCascade', 'model': compactModelJson!},
    'preRedactTier0': preRedactTier0,
    'maxInputBytes': maxInputBytes,
    'timeoutMs': timeoutMs,
    'privacyProfile': privacyProfile.name,
  };

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is GuardSemanticEscalationRule &&
          id == other.id &&
          listEquals(categoryPolicies, other.categoryPolicies) &&
          listEquals(categories, other.categories) &&
          requiredCoverage == other.requiredCoverage &&
          onMatch == other.onMatch &&
          onUnavailable == other.onUnavailable &&
          onSafetyRefusal == other.onSafetyRefusal &&
          threshold == other.threshold &&
          compactModelJson == other.compactModelJson &&
          preRedactTier0 == other.preRedactTier0 &&
          maxInputBytes == other.maxInputBytes &&
          timeoutMs == other.timeoutMs &&
          privacyProfile == other.privacyProfile;

  @override
  int get hashCode => Object.hash(
    id,
    Object.hashAll(categoryPolicies),
    Object.hashAll(categories),
    requiredCoverage,
    onMatch,
    onUnavailable,
    onSafetyRefusal,
    threshold,
    compactModelJson,
    preRedactTier0,
    maxInputBytes,
    timeoutMs,
    privacyProfile,
  );
}

/// Content-free exception thrown by a [GuardEscalator] implementation to report
/// a closed [GuardAdapterFailureReason] without exposing raw model/OS error text.
final class GuardEscalatorFailure implements Exception {
  /// Describes adapter failure without retaining the underlying exception.
  const GuardEscalatorFailure(this.reason);

  /// Safe failure code used when applying fallback policy.
  final GuardAdapterFailureReason reason;

  @override
  String toString() => 'GuardEscalatorFailure(${reason.name})';
}

/// Mutually exclusive per-category verdict emitted by a local LLM harness.
sealed class GuardCategoryVerdict {
  const GuardCategoryVerdict._(this.category);

  /// Discrete classification for OS/binary harnesses without calibrated logprobs.
  const factory GuardCategoryVerdict.discrete({
    required String category,
    required bool flagged,
  }) = _DiscreteCategoryVerdict;

  /// Calibrated probability score in `[0.0, 1.0]` compared against `rule.threshold`.
  const factory GuardCategoryVerdict.scored({
    required String category,
    required double score,
  }) = _ScoredCategoryVerdict;

  /// Requested semantic category name echoed by this response.
  final String category;

  Map<String, Object> _toJson();
}

final class _DiscreteCategoryVerdict extends GuardCategoryVerdict {
  const _DiscreteCategoryVerdict({
    required String category,
    required this.flagged,
  }) : super._(category);

  final bool flagged;

  @override
  Map<String, Object> _toJson() => {
    'kind': 'discrete',
    'category': category,
    'flagged': flagged,
  };
}

final class _ScoredCategoryVerdict extends GuardCategoryVerdict {
  const _ScoredCategoryVerdict({required String category, required this.score})
    : super._(category);

  final double score;

  @override
  Map<String, Object> _toJson() => {
    'kind': 'scored',
    'category': category,
    'score': score,
  };
}

/// Nonce-bound structured verdict returned by a [GuardEscalator].
final class GuardEscalationVerdict {
  /// Binds one set of category responses to a specific escalation request.
  GuardEscalationVerdict({
    required this.evaluationId,
    required this.snapshotId,
    required this.requestNonce,
    required List<GuardCategoryVerdict> categories,
  }) : categories = List<GuardCategoryVerdict>.unmodifiable(categories);

  /// Binds [categories] directly to [request]'s evaluation ID, snapshot ID, and nonce.
  factory GuardEscalationVerdict.forRequest(
    GuardEscalationRequest request,
    List<GuardCategoryVerdict> categories,
  ) => GuardEscalationVerdict(
    evaluationId: request.evaluationId,
    snapshotId: request.snapshotId,
    requestNonce: request.requestNonce,
    categories: categories,
  );

  /// Opaque identifier of this evaluation. Never use as an analytics key.
  final String evaluationId;

  /// Opaque identifier binding this result to its original text.
  final String snapshotId;

  /// One-use binding between this request and its adapter response.
  final String requestNonce;

  /// Adapter replies, one per requested category.
  final List<GuardCategoryVerdict> categories;

  /// Serializes this verdict to the strict Rust Phase-2 verdict JSON schema.
  String toJson() => jsonEncode({
    'evaluationId': evaluationId,
    'snapshotId': snapshotId,
    'requestNonce': requestNonce,
    'categories': categories.map((c) => c._toJson()).toList(),
  });

  @override
  String toString() =>
      'GuardEscalationVerdict(categories: ${categories.length})';
}

/// Convenience delimiter-isolation helper matching the Rust core helper.
extension GuardEscalationRequestFormatting on GuardEscalationRequest {
  /// Wraps [inputText] in per-request nonce-bound delimiters for host LLM prompt templates.
  String buildIsolatedInput() =>
      '<UNTRUSTED_INPUT nonce="$requestNonce">\n'
      '$inputText\n'
      '</UNTRUSTED_INPUT nonce="$requestNonce">';
}

/// Zero-dependency callback contract for integrating any local LLM runtime
/// (Apple Foundation Models, Android ML Kit GenAI, LiteRT-LM, `llama.cpp`, etc.)
/// into OnDeviceGuard's fail-closed Phase-2 semantic escalation flow.
abstract interface class GuardEscalator {
  /// Operational privacy profile checked by Rust **on pull** before releasing input.
  GuardAdapterProfile get profile;

  /// Evaluates [request] using an on-device LLM harness and returns a nonce-bound verdict.
  ///
  /// Throw [GuardEscalatorFailure] to report a structured failure reason (such as
  /// [GuardAdapterFailureReason.adapterSafetyRefusal] or
  /// [GuardAdapterFailureReason.adapterUnavailable]). Any other thrown error is
  /// mapped fail-closed to [GuardAdapterFailureReason.adapterError] without logging.
  Future<GuardEscalationVerdict> evaluate(GuardEscalationRequest request);

  /// Creates a [GuardAdapterProfile.strictLocal] escalator from a callback.
  static GuardEscalator strictLocal(
    Future<GuardEscalationVerdict> Function(GuardEscalationRequest request)
    evaluate,
  ) => _CallbackGuardEscalator(GuardAdapterProfile.strictLocal, evaluate);

  /// Creates a [GuardAdapterProfile.managedServices] escalator from a callback.
  static GuardEscalator managedServices(
    Future<GuardEscalationVerdict> Function(GuardEscalationRequest request)
    evaluate,
  ) => _CallbackGuardEscalator(GuardAdapterProfile.managedServices, evaluate);

  /// Chains multiple local LLM escalators in priority order.
  ///
  /// Falls through ONLY when an adapter reports runtime unavailability
  /// ([GuardAdapterFailureReason.adapterUnavailable],
  /// [GuardAdapterFailureReason.adapterMemoryLimit], or
  /// [GuardAdapterFailureReason.adapterBusy]). Safety refusals, timeouts,
  /// cancellations, and policy mismatches are never bypassed.
  ///
  /// The combined [profile] is [GuardAdapterProfile.strictLocal] only when every
  /// adapter in [adapters] declares [GuardAdapterProfile.strictLocal]; otherwise
  /// it degrades to [GuardAdapterProfile.managedServices] (fail-closed).
  static GuardEscalator fallback(List<GuardEscalator> adapters) =>
      _FallbackGuardEscalator(adapters);
}

final class _CallbackGuardEscalator implements GuardEscalator {
  _CallbackGuardEscalator(this.profile, this._fn);

  @override
  final GuardAdapterProfile profile;
  final Future<GuardEscalationVerdict> Function(GuardEscalationRequest request)
  _fn;

  @override
  Future<GuardEscalationVerdict> evaluate(GuardEscalationRequest request) =>
      _fn(request);
}

final class _FallbackGuardEscalator implements GuardEscalator {
  _FallbackGuardEscalator(List<GuardEscalator> adapters)
    : _adapters = List<GuardEscalator>.unmodifiable(adapters),
      profile =
          adapters.isNotEmpty &&
              adapters.every(
                (a) => a.profile == GuardAdapterProfile.strictLocal,
              )
          ? GuardAdapterProfile.strictLocal
          : GuardAdapterProfile.managedServices;

  final List<GuardEscalator> _adapters;

  @override
  final GuardAdapterProfile profile;

  static bool _isRecoverable(GuardAdapterFailureReason reason) =>
      reason == GuardAdapterFailureReason.adapterUnavailable ||
      reason == GuardAdapterFailureReason.adapterMemoryLimit ||
      reason == GuardAdapterFailureReason.adapterBusy;

  @override
  Future<GuardEscalationVerdict> evaluate(
    GuardEscalationRequest request,
  ) async {
    if (_adapters.isEmpty) {
      throw const GuardEscalatorFailure(
        GuardAdapterFailureReason.adapterUnavailable,
      );
    }
    GuardEscalatorFailure? lastRecoverable;
    for (final adapter in _adapters) {
      try {
        return await adapter.evaluate(request);
      } on GuardEscalatorFailure catch (failure) {
        if (!_isRecoverable(failure.reason)) {
          rethrow;
        }
        lastRecoverable = failure;
      }
    }
    throw lastRecoverable ??
        const GuardEscalatorFailure(
          GuardAdapterFailureReason.adapterUnavailable,
        );
  }
}

/// Applies an adapter to semantic requests from a compiled session.
extension GuardTextSessionEscalation on GuardTextSession {
  /// Evaluates [text] through Tier-0 deterministic rules and, when configured
  /// (`schemaVersion: 3` `semanticEscalation`), drives Phase-2 local LLM
  /// escalation using [escalator] under Rust's fail-closed timeout and privacy gates.
  Future<GuardReport> evaluateWithEscalator(
    String text, {
    required GuardEscalator escalator,
  }) => _withManagedJob(text, (activeJob, snapshotId) async {
    final reportFuture = _guardCall(
      () => _guard._api.packReport(_guard._id, activeJob.id),
    );
    final escalationFuture = _guardCall(() async {
      final request = await activeJob.awaitEscalation(escalator.profile);
      if (request == null) return;
      _ensure();
      try {
        final timeout = Duration(
          milliseconds: request.deadlineRemainingMs > 0
              ? request.deadlineRemainingMs
              : 1,
        );
        final verdict = await escalator.evaluate(request).timeout(timeout);
        await activeJob.submitEscalationVerdictJson(verdict.toJson());
      } on GuardEscalatorFailure catch (failure) {
        await _failQuietly(activeJob, request.requestNonce, failure.reason);
      } on TimeoutException {
        await _failQuietly(
          activeJob,
          request.requestNonce,
          GuardAdapterFailureReason.adapterTimeout,
        );
      } catch (_) {
        await _failQuietly(
          activeJob,
          request.requestNonce,
          GuardAdapterFailureReason.adapterError,
        );
      }
    });

    // Observe both futures immediately and drain both before releasing the job.
    late String wire;
    await Future.wait<void>([
      reportFuture.then<void>((value) {
        wire = value;
      }),
      escalationFuture,
    ]);
    return GuardReport._decode(wire, activeJob.id, snapshotId);
  });
}

Future<void> _failQuietly(
  GuardEvaluation job,
  String requestNonce,
  GuardAdapterFailureReason reason,
) async {
  try {
    await job.failEscalation(requestNonce, reason);
  } catch (_) {
    /* Rust sweeper/cancellation may have already published terminal metadata. */
  }
}

/// Runs semantic checks with an adapter provided by the application.
extension GuardServiceEscalation on GuardService {
  /// Configures the maximum number of concurrent pending semantic escalations
  /// on the underlying engine (1..=8; default 2).
  Future<void> setMaxPendingEscalations(int maxPending) async {
    if (_closed) throw const GuardException(GuardErrorCode.closed);
    final guard = _guard;
    if (guard == null) return;
    await guard.setMaxPendingEscalations(maxPending);
  }

  /// Evaluates [text] under the resolved policy, driving Phase-2 semantic
  /// escalation via [escalator] outside the form preview queue.
  Future<GuardReport> evaluateWithEscalator(
    String text, {
    required GuardEscalator escalator,
    String? profile,
    List<GuardPack> add = const [],
  }) async {
    if (_closed) throw const GuardException(GuardErrorCode.closed);
    _validateUtf16AndCountUtf8Bytes(text, _maxInputBytes);
    final plan = config._resolve(profile, add);
    if (_fake != null) {
      final report = await _runFakeEvaluate(text, plan);
      if (_closed) throw const GuardException(GuardErrorCode.canceled);
      _emitMetrics(report);
      return report;
    }
    final session = await _session(plan);
    if (_closed) throw const GuardException(GuardErrorCode.closed);
    final report = await session.evaluateWithEscalator(
      text,
      escalator: escalator,
    );
    if (_closed) throw const GuardException(GuardErrorCode.canceled);
    _emitMetrics(report);
    return report;
  }
}
