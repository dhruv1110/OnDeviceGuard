import 'dart:convert';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:ondevice_guard/ondevice_guard.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('Shared contract corpus through native plugin', (tester) async {
    final corpus =
        jsonDecode(await rootBundle.loadString('assets/contract-v1.json'))
            as Map<String, dynamic>;
    final guard = await OnDeviceGuard.create();
    final packs =
        jsonDecode(await rootBundle.loadString('assets/contract-v2.json'))
            as Map<String, dynamic>;
    for (final c in packs['cases'] as List) {
      final session = await guard.createTextSession(
        GuardPlan.compose([GuardPack.ref(c['pack'] as String)]),
      );
      try {
        final report = await session.evaluate(c['text'] as String);
        final detectors = report.findings.map((f) => f['detector']).toList();
        if (report.status.name != c['status'] ||
            report.action.name != c['action'] ||
            report.canSubmit != (c['action'] == 'allow') ||
            jsonEncode(detectors) != jsonEncode(c['detectors'])) {
          throw StateError('pack_contract_failed');
        }
      } finally {
        await session.close();
      }
    }
    final policy = await guard.validatePolicy(supportedPiiAndSecretsPolicy());
    for (final c in corpus['cases'] as List) {
      final snapshot = await guard.captureText(c['text'] as String);
      final job = await guard.startText(snapshot, policy);
      final result = await job.result;
      expect(result.status.name, c['status'], reason: c['id'] as String);
      expect(result.action.name, c['action'], reason: c['id'] as String);
      expect(
        result.findings.map((f) => f.detector.name).toList()..sort(),
        (c['detectors'] as List).cast<String>()..sort(),
        reason: c['id'] as String,
      );
      if (c['redacted'] != null) {
        expect(await job.readRedactedText(), c['redacted']);
      }
      await job.release();
      await snapshot.release();
    }
    final customPolicy = await guard.validatePolicy(
      GuardPolicy(
        id: 'grapheme',
        version: '1',
        rules: [
          GuardRule(
            id: 'custom',
            detector: GuardDetector.customRegex,
            required: true,
            onMatch: GuardAction.redact,
            onUnavailable: GuardUnavailable.needsReview,
            pattern: 'e',
            allowlist: [],
          ),
        ],
      ),
    );
    final customSnapshot = await guard.captureText('e\u0301x');
    final customJob = await guard.startText(customSnapshot, customPolicy);
    final customResult = await customJob.result;
    expect(customResult.findings.single.endUtf8, 3);
    expect(customResult.findings.single.endUtf16, 2);
    expect(await customJob.readRedactedText(), '[REDACTED_CUSTOM]x');
    await customJob.release();
    await customSnapshot.release();
    await customPolicy.release();
    final s = await guard.captureText('x' * 250000);
    final j = await guard.startText(s, policy);
    final ack = await j.cancel();
    final result = await j.result;
    if (ack == GuardCancelAck.requested) {
      expect(result.status, GuardStatus.canceled);
    }
    await j.release();
    await s.release();
    await policy.release();
    await guard.close();
  });
}
