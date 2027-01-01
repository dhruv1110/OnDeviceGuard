/// On-device text checks and redaction. Hold the original on failed or incomplete checks.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';
import 'package:flutter/foundation.dart'
    show kDebugMode, kReleaseMode, listEquals, mapEquals, setEquals;
import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart' show SchedulerPhase;
import 'package:flutter/semantics.dart' show SemanticsService;
import 'package:flutter/services.dart'
    show PlatformException, TextInputFormatter, rootBundle;
import 'package:meta/meta.dart' show internal;
import 'src/guard.g.dart';
export 'src/guard.g.dart'
    show
        GuardAction,
        GuardStatus,
        GuardDetector,
        GuardUnavailable,
        GuardCoverageState,
        GuardCancelAck,
        GuardLimits,
        GuardRule,
        GuardPolicy,
        GuardFinding,
        GuardCoverage,
        GuardResult,
        GuardCapabilities,
        GuardDiagnostics,
        GuardStreamEmitMode,
        GuardUnboundedCustomMode,
        GuardAdapterProfile,
        GuardAdapterFailureReason,
        GuardSubmitAck,
        GuardStreamConfig,
        GuardStreamStep,
        GuardStreamFinal,
        GuardEscalationRequest;

part 'src/errors.dart';
part 'src/impact.dart';
part 'src/pack_ids.dart';
part 'src/plans.dart';
part 'src/highlight_controller.dart';
part 'src/service.dart';
part 'src/streaming.dart';
part 'src/escalation.dart';
part 'src/forms.dart';
part 'src/workflow.dart';

/// The supported, deterministic baseline. It does not detect every kind of PII.
GuardPolicy supportedPiiAndSecretsPolicy() => GuardPolicy(
  id: 'supportedPiiAndSecrets',
  version: '1',
  rules: [
    for (final detector in const [
      GuardDetector.paymentCard,
      GuardDetector.iban,
      GuardDetector.usSsn,
      GuardDetector.githubPat,
      GuardDetector.privateKey,
    ])
      GuardRule(
        id: detector.name,
        detector: detector,
        required: true,
        onMatch: GuardAction.redact,
        onUnavailable: GuardUnavailable.needsReview,
        allowlist: [],
      ),
  ],
);

/// Runtime checks are local. Integrators own consent, policy and submission.
final class OnDeviceGuard {
  OnDeviceGuard._(this._api, this._id, this.capabilities, this._maxInputBytes);
  final GuardHostApi _api;
  final String _id;

  /// Features reported by the loaded native engine.
  final GuardCapabilities capabilities;
  final int _maxInputBytes;
  Future<void>? _closing;

  /// Bundled attributions for the host application's licenses screen.
  static Future<String> thirdPartyNotices() =>
      rootBundle.loadString('packages/ondevice_guard/THIRD_PARTY_NOTICES.txt');

  /// Creates a local engine with validated budgets.
  ///
  /// Set [showDeveloperNotice] to `false` to suppress the one-time debug notice.
  /// Release and profile builds are always silent regardless of this flag.
  static Future<OnDeviceGuard> create({
    GuardLimits? limits,
    bool showDeveloperNotice = true,
  }) => _guardCall(() async {
    final api = GuardHostApi();
    final safeLimits = _cloneLimits(limits);
    final maxInputBytes = safeLimits?.maxInputBytes ?? 262144;
    final created = await api.createEngine(
      safeLimits,
      kDebugMode && showDeveloperNotice,
    );
    return OnDeviceGuard._(
      api,
      created.engineId,
      created.capabilities,
      maxInputBytes,
    );
  });

  void _checkOpen() {
    if (_closing != null) {
      throw const GuardException(GuardErrorCode.closed);
    }
  }

  /// Captures bounded UTF-8 input. Release the returned snapshot after admission.
  Future<GuardTextSnapshot> captureText(String text) => _guardCall(() async {
    _checkOpen();
    // Single-pass UTF-16 unpaired-surrogate check + UTF-8 byte budget preflight
    // before allocating channel lists or native copies.
    _validateUtf16AndCountUtf8Bytes(text, _maxInputBytes);
    final id = await _api.captureText(_id, text.codeUnits);
    return GuardTextSnapshot._(this, id);
  });

  /// Validates a legacy policy and returns an engine-bound handle.
  Future<GuardValidatedPolicy> validatePolicy(GuardPolicy policy) =>
      _guardCall(() async {
        _checkOpen();
        if (policy.rules.isEmpty) {
          throw const GuardException(
            GuardErrorCode.invalidPolicy,
            reason: 'emptyRuleSet',
          );
        }
        if (policy.rules.length > 64) {
          throw const GuardException(
            GuardErrorCode.invalidPolicy,
            reason: 'policyRuleCountQuota',
          );
        }
        return GuardValidatedPolicy._(
          this,
          await _api.validatePolicy(_id, policy),
        );
      });

  /// Admission returns a handle; completion and cancellation are independent.
  Future<GuardEvaluation> startText(
    GuardTextSnapshot snapshot,
    GuardValidatedPolicy policy,
  ) => _startText(snapshot, policy, false);

  Future<GuardEvaluation> _startText(
    GuardTextSnapshot snapshot,
    GuardValidatedPolicy policy,
    bool preview,
  ) => _guardCall(() async {
    _checkOpen();
    if (!identical(snapshot._owner, this) || !identical(policy._owner, this)) {
      throw const GuardException(GuardErrorCode.invalidReference);
    }
    snapshot._check();
    policy._check();
    return GuardEvaluation._(
      this,
      await _api.startText(_id, snapshot.id, policy._id, preview),
    );
  });

  /// Reads local operation counts across all sessions sharing this engine.
  Future<GuardImpactMetrics> impactMetrics() => _guardCall(() async {
    _checkOpen();
    return GuardImpactMetrics._decode(await _api.exportImpactMetrics(_id));
  });

  /// Copies the aggregate counters into a versioned JSON object in memory.
  Future<Map<String, Object>> exportImpactMetrics() async =>
      (await impactMetrics()).toJson();

  /// Samples queue, memory and execution statistics for the open engine.
  Future<GuardDiagnostics> diagnostics() => _guardCall(() {
    _checkOpen();
    return _api.diagnostics(_id);
  });

  /// Exports an allowlisted, strictly content-free JSON diagnostics bundle (PRD FR-6).
  /// Never contains user text, content hashes, policy/rule labels, paths, or exceptions.
  Future<Map<String, Object?>> exportDiagnosticsBundle() =>
      _guardCall(() async {
        _checkOpen();
        final raw = await _api.exportDiagnosticsBundle(_id);
        return Map<String, Object?>.unmodifiable(
          jsonDecode(raw) as Map<String, dynamic>,
        );
      });

  /// Normalizes a lexicon term or allowlist entry using the engine's exact Rust lexicon pipeline.
  static Future<String> normalizeLexiconTerm(
    String term, {
    bool foldObfuscation = true,
  }) => _guardCall(
    () => GuardHostApi().normalizeLexiconTerm(term, foldObfuscation),
  );

  /// Starts a bounded streaming evaluation session for a validated policy or compiled plan.
  Future<GuardStreamSession> startStream(
    GuardValidatedPolicy policy, {
    GuardStreamConfig? config,
  }) => _guardCall(() async {
    _checkOpen();
    if (!identical(policy._owner, this)) {
      throw const GuardException(GuardErrorCode.invalidReference);
    }
    policy._check();
    final streamId = await _api.startStream(_id, policy._id, config);
    return GuardStreamSession._(this, streamId);
  });

  /// Configures maximum concurrent in-flight semantic escalations (1..=8; default 2).
  Future<void> setMaxPendingEscalations(int maxPending) => _guardCall(() {
    _checkOpen();
    return _api.setMaxPendingEscalations(_id, maxPending);
  });

  /// Idempotent; waits for worker quiescence and revokes artifact reads.
  Future<void> close() => _closing ??= _guardCall(() => _api.close(_id));
}

/// Immutable native text capture. Release after the job has been admitted.
final class GuardTextSnapshot {
  GuardTextSnapshot._(this._owner, this.id);
  final OnDeviceGuard _owner;

  /// Engine-scoped reference for the captured input.
  final String id;
  Future<void>? _released;
  void _check() {
    if (_released != null) {
      throw const GuardException(GuardErrorCode.releasedReference);
    }
  }

  /// Releases this capture. Admitted jobs retain their own references.
  Future<void> release() => _released ??= _guardCall(
    () => _owner._closing ?? _owner._api.releaseSnapshot(_owner._id, id),
  );
}

/// Engine-bound policy handle. Release when no longer needed for new jobs.
final class GuardValidatedPolicy {
  GuardValidatedPolicy._(this._owner, this._id);
  final OnDeviceGuard _owner;
  final String _id;
  Future<void>? _released;
  void _check() {
    if (_released != null) {
      throw const GuardException(GuardErrorCode.releasedReference);
    }
  }

  /// Releases this policy handle and prevents new starts through it.
  Future<void> release() => _released ??= _guardCall(
    () => _owner._closing ?? _owner._api.releasePolicy(_owner._id, _id),
  );
}

/// Low-level job handle. Always release it after reading the result and any copy.
final class GuardEvaluation {
  GuardEvaluation._(this._owner, this.id);
  final OnDeviceGuard _owner;

  /// Opaque native job identifier. Keep it out of logs.
  final String id;
  Future<GuardResult>? _result;
  Future<void>? _released;
  void _check() {
    if (_released != null) {
      throw const GuardException(GuardErrorCode.releasedReference);
    }
  }

  /// Shared terminal metadata for a legacy policy. Read before release.
  Future<GuardResult> get result {
    _check();
    return _result ??= _guardCall(() => _owner._api.result(_owner._id, id));
  }

  /// Requests cooperative cancellation and reports if completion already won.
  Future<GuardCancelAck> cancel() => _guardCall(() {
    _check();
    return _owner._api.cancel(_owner._id, id);
  });

  /// Only available for a complete `redact` decision. Use this returned text
  /// for submission; caller-owned copies cannot subsequently be revoked.
  Future<String> readRedactedText() => _guardCall(() {
    _check();
    _owner._checkOpen();
    return _owner._api.readRedactedText(_owner._id, id);
  });

  /// Awaits a Phase-2 semantic escalation request, enforcing [adapterProfile]
  /// on pull before releasing input text.
  Future<GuardEscalationRequest?> awaitEscalation(
    GuardAdapterProfile adapterProfile,
  ) => _guardCall(() {
    _check();
    return _owner._api.awaitEscalation(_owner._id, id, adapterProfile);
  });

  /// Validates and submits a JSON Phase-2 semantic escalation verdict.
  Future<GuardSubmitAck> submitEscalationVerdictJson(String verdictJson) =>
      _guardCall(() {
        _check();
        return _owner._api.submitEscalationVerdictJson(
          _owner._id,
          id,
          verdictJson,
        );
      });

  /// Reports a content-free adapter failure for a pending Phase-2 escalation.
  Future<GuardSubmitAck> failEscalation(
    String requestNonce,
    GuardAdapterFailureReason reason,
  ) => _guardCall(() {
    _check();
    return _owner._api.failEscalation(_owner._id, id, requestNonce, reason);
  });

  /// Invalidates this handle and cancels unfinished work. Safe to repeat.
  Future<void> release() => _released ??= _guardCall(
    () => _owner._closing ?? _owner._api.releaseJob(_owner._id, id),
  );
}
