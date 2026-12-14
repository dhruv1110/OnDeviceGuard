import 'dart:async';
import 'dart:convert';
import 'package:flutter/foundation.dart'
    show kDebugMode, kReleaseMode, listEquals, mapEquals, setEquals;
import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart' show SchedulerPhase;
import 'package:flutter/semantics.dart' show SemanticsService;
import 'package:flutter/services.dart'
    show PlatformException, TextInputFormatter, rootBundle;
import 'package:meta/meta.dart' show visibleForTesting;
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
        GuardDiagnostics;

part 'src/errors.dart';
part 'src/pack_ids.dart';
part 'src/plans.dart';
part 'src/highlight_controller.dart';
part 'src/service.dart';
part 'src/forms.dart';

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

  Future<GuardTextSnapshot> captureText(String text) => _guardCall(() async {
    _checkOpen();
    // Single-pass UTF-16 unpaired-surrogate check + UTF-8 byte budget preflight
    // before allocating channel lists or native copies.
    _validateUtf16AndCountUtf8Bytes(text, _maxInputBytes);
    final id = await _api.captureText(_id, text.codeUnits);
    return GuardTextSnapshot._(this, id);
  });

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
  ) => _guardCall(() async {
    _checkOpen();
    if (!identical(snapshot._owner, this) || !identical(policy._owner, this)) {
      throw const GuardException(GuardErrorCode.invalidReference);
    }
    snapshot._check();
    policy._check();
    return GuardEvaluation._(
      this,
      await _api.startText(_id, snapshot.id, policy._id),
    );
  });

  Future<GuardDiagnostics> diagnostics() => _guardCall(() {
    _checkOpen();
    return _api.diagnostics(_id);
  });

  /// Idempotent; waits for worker quiescence and revokes artifact reads.
  Future<void> close() => _closing ??= _guardCall(() => _api.close(_id));
}

final class GuardTextSnapshot {
  GuardTextSnapshot._(this._owner, this.id);
  final OnDeviceGuard _owner;
  final String id;
  Future<void>? _released;
  void _check() {
    if (_released != null) {
      throw const GuardException(GuardErrorCode.releasedReference);
    }
  }

  Future<void> release() => _released ??= _guardCall(
    () => _owner._closing ?? _owner._api.releaseSnapshot(_owner._id, id),
  );
}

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

  Future<void> release() => _released ??= _guardCall(
    () => _owner._closing ?? _owner._api.releasePolicy(_owner._id, _id),
  );
}

final class GuardEvaluation {
  GuardEvaluation._(this._owner, this.id);
  final OnDeviceGuard _owner;
  final String id;
  Future<GuardResult>? _result;
  Future<void>? _released;
  void _check() {
    if (_released != null) {
      throw const GuardException(GuardErrorCode.releasedReference);
    }
  }

  Future<GuardResult> get result {
    _check();
    return _result ??= _guardCall(() => _owner._api.result(_owner._id, id));
  }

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

  Future<void> release() => _released ??= _guardCall(
    () => _owner._closing ?? _owner._api.releaseJob(_owner._id, id),
  );
}
