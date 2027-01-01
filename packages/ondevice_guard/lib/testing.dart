/// Synthetic service and report factories for Flutter tests only.
library;

import 'dart:async';
import 'package:flutter/foundation.dart' show kReleaseMode;
import 'package:meta/meta.dart' show visibleForTesting;
import 'ondevice_guard.dart';

/// Creates an in-memory [GuardService] for Flutter unit and widget tests
/// without requiring native binaries or mocking internal Pigeon channels.
///
/// Hard-blocked in release builds ([kReleaseMode]) to prevent accidental
/// fail-open deployment. Preserves [GuardService]'s field-size bounds,
/// closed-state checks, and [GuardReport.canSubmit] invariants.
@visibleForTesting
GuardService createFakeGuardService({
  GuardConfig? config,
  GuardLimits? limits,
  FutureOr<GuardReport> Function(String text, GuardPlan plan)? onEvaluate,
  FutureOr<GuardRedactionResult> Function(String text, GuardPlan plan)?
  onRedact,
  void Function(GuardEvaluationMetrics)? onEvaluation,
}) {
  if (kReleaseMode) {
    throw UnsupportedError(
      'FakeGuardService cannot be used in release builds.',
    );
  }
  return GuardService.internalFake(
    config: config ?? GuardConfig(),
    limits: limits,
    onEvaluate: onEvaluate,
    onRedact: onRedact,
    onEvaluation: onEvaluation,
  );
}

/// Builds a synthetic clean [GuardReport] for widget/unit tests.
/// Blocked in release builds.
@visibleForTesting
GuardReport fakeAllowReport({
  String evaluationId = 'fake-eval',
  String snapshotId = 'fake-snap',
  String policyId = 'fake-policy',
  String policyVersion = '1',
  List<String> packs = const ['baseline.supportedPiiAndSecrets@v1'],
  int elapsedMicros = 10,
  int queueWaitMicros = 0,
}) {
  if (kReleaseMode) {
    throw UnsupportedError('fakeAllowReport cannot be used in release builds.');
  }
  return GuardReport.internalFake(
    evaluationId: evaluationId,
    snapshotId: snapshotId,
    policyId: policyId,
    policyVersion: policyVersion,
    status: GuardStatus.complete,
    action: GuardAction.allow,
    canSubmit: true,
    packs: packs,
    findings: const [],
    coverage: const [
      GuardPackCoverage(
        ruleId: 'paymentCard@v1',
        detector: 'paymentCard@v1',
        required: true,
        state: GuardCoverageState.completed,
        processedUtf8Bytes: 1,
      ),
    ],
    warnings: const [],
    elapsedMicros: elapsedMicros,
    queueWaitMicros: queueWaitMicros,
  );
}

/// Builds a synthetic matched [GuardReport] for widget/unit tests.
/// Blocked in release builds.
@visibleForTesting
GuardReport fakeMatchReport({
  GuardAction action = GuardAction.redact,
  List<GuardPackFinding> findings = const [
    GuardPackFinding(
      startUtf8: 0,
      endUtf8: 4,
      startUtf16: 0,
      endUtf16: 4,
      detector: 'emailAddress@v1',
      ruleId: 'emailAddress@v1',
      category: 'piiContact',
      evidence: 'deterministicPattern',
    ),
  ],
  List<String> packs = const ['contact.email@v1'],
  String evaluationId = 'fake-eval',
  String snapshotId = 'fake-snap',
  String policyId = 'fake-policy',
  String policyVersion = '1',
  int elapsedMicros = 10,
  int queueWaitMicros = 0,
}) {
  if (kReleaseMode) {
    throw UnsupportedError('fakeMatchReport cannot be used in release builds.');
  }
  return GuardReport.internalFake(
    evaluationId: evaluationId,
    snapshotId: snapshotId,
    policyId: policyId,
    policyVersion: policyVersion,
    status: GuardStatus.complete,
    action: action,
    canSubmit: false,
    packs: packs,
    findings: findings,
    coverage: const [
      GuardPackCoverage(
        ruleId: 'emailAddress@v1',
        detector: 'emailAddress@v1',
        required: true,
        state: GuardCoverageState.completed,
        processedUtf8Bytes: 4,
      ),
    ],
    warnings: const [],
    elapsedMicros: elapsedMicros,
    queueWaitMicros: queueWaitMicros,
  );
}

/// Builds a synthetic incomplete [GuardReport] for widget/unit tests.
/// Blocked in release builds.
@visibleForTesting
GuardReport fakeIncompleteReport({
  String reason = 'deadlineExceeded',
  GuardAction action = GuardAction.needsReview,
  String evaluationId = 'fake-eval',
  String snapshotId = 'fake-snap',
  String policyId = 'fake-policy',
  String policyVersion = '1',
}) {
  if (kReleaseMode) {
    throw UnsupportedError(
      'fakeIncompleteReport cannot be used in release builds.',
    );
  }
  return GuardReport.internalFake(
    evaluationId: evaluationId,
    snapshotId: snapshotId,
    policyId: policyId,
    policyVersion: policyVersion,
    status: GuardStatus.incomplete,
    action: action,
    canSubmit: false,
    packs: const ['baseline.supportedPiiAndSecrets@v1'],
    findings: const [],
    coverage: [
      GuardPackCoverage(
        ruleId: 'paymentCard@v1',
        detector: 'paymentCard@v1',
        required: true,
        state: GuardCoverageState.limitExceeded,
        processedUtf8Bytes: 0,
        reason: reason,
      ),
    ],
    warnings: [reason],
    elapsedMicros: 0,
    queueWaitMicros: 0,
  );
}
