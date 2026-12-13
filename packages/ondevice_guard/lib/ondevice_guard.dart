import 'dart:async';
import 'dart:convert';
import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart' show SchedulerPhase;
import 'package:flutter/foundation.dart' show kDebugMode, listEquals, setEquals;
import 'package:flutter/services.dart' show PlatformException, rootBundle;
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

part 'src/pack_ids.dart';
part 'src/plans.dart';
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
  static Future<OnDeviceGuard> create({GuardLimits? limits}) async {
    final api = GuardHostApi();
    final maxInputBytes = limits?.maxInputBytes ?? 262144;
    final created = await api.createEngine(limits, kDebugMode);
    return OnDeviceGuard._(
      api,
      created.engineId,
      created.capabilities,
      maxInputBytes,
    );
  }

  void _checkOpen() {
    if (_closing != null) throw StateError('Guard is closed');
  }

  Future<GuardTextSnapshot> captureText(String text) async {
    _checkOpen();
    // UTF-16 units never exceed the UTF-8 bytes of a valid string. Reject
    // oversized inputs before constructing a channel list or native copies.
    if (text.length > _maxInputBytes) {
      throw PlatformException(code: 'InputTooLarge');
    }
    final id = await _api.captureText(_id, text.codeUnits);
    return GuardTextSnapshot._(this, id);
  }

  Future<GuardValidatedPolicy> validatePolicy(GuardPolicy policy) async {
    _checkOpen();
    if (policy.rules.isEmpty || policy.rules.length > 64) {
      throw PlatformException(code: 'InvalidPolicy');
    }
    return GuardValidatedPolicy._(this, await _api.validatePolicy(_id, policy));
  }

  /// Admission returns a handle; completion and cancellation are independent.
  Future<GuardEvaluation> startText(
    GuardTextSnapshot snapshot,
    GuardValidatedPolicy policy,
  ) async {
    _checkOpen();
    if (!identical(snapshot._owner, this) || !identical(policy._owner, this)) {
      throw ArgumentError('Reference belongs to another guard');
    }
    snapshot._check();
    policy._check();
    return GuardEvaluation._(
      this,
      await _api.startText(_id, snapshot.id, policy._id),
    );
  }

  Future<GuardDiagnostics> diagnostics() {
    _checkOpen();
    return _api.diagnostics(_id);
  }

  /// Idempotent; waits for worker quiescence and revokes artifact reads.
  Future<void> close() => _closing ??= _api.close(_id);
}

final class GuardTextSnapshot {
  GuardTextSnapshot._(this._owner, this.id);
  final OnDeviceGuard _owner;
  final String id;
  Future<void>? _released;
  void _check() {
    if (_released != null) throw StateError('Snapshot released');
  }

  Future<void> release() => _released ??=
      _owner._closing ?? _owner._api.releaseSnapshot(_owner._id, id);
}

final class GuardValidatedPolicy {
  GuardValidatedPolicy._(this._owner, this._id);
  final OnDeviceGuard _owner;
  final String _id;
  Future<void>? _released;
  void _check() {
    if (_released != null) throw StateError('Policy released');
  }

  Future<void> release() => _released ??=
      _owner._closing ?? _owner._api.releasePolicy(_owner._id, _id);
}

final class GuardEvaluation {
  GuardEvaluation._(this._owner, this.id);
  final OnDeviceGuard _owner;
  final String id;
  Future<GuardResult>? _result;
  Future<void>? _released;
  void _check() {
    if (_released != null) throw StateError('Evaluation released');
  }

  Future<GuardResult> get result {
    _check();
    return _result ??= _owner._api.result(_owner._id, id);
  }

  Future<GuardCancelAck> cancel() {
    _check();
    return _owner._api.cancel(_owner._id, id);
  }

  /// Only available for a complete `redact` decision. Use this returned text
  /// for submission; caller-owned copies cannot subsequently be revoked.
  Future<String> readRedactedText() {
    _check();
    _owner._checkOpen();
    return _owner._api.readRedactedText(_owner._id, id);
  }

  Future<void> release() =>
      _released ??= _owner._closing ?? _owner._api.releaseJob(_owner._id, id);
}
