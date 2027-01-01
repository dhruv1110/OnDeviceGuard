import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:ondevice_guard/ondevice_guard.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('Read local impact through the native bridge', (tester) async {
    final service = await GuardService.create();
    try {
      final snapshots = <int>[];
      final exports = <int>[];
      // Warm up the worker and both transport paths before recording timings.
      for (var round = 0; round <= 100; round++) {
        final copy = await service.redact('Card 4111 1111 1111 1111.');
        expect(copy.redactedText == 'Card [REDACTED_PAYMENT_CARD].', isTrue);
        final timer = Stopwatch()..start();
        final result = await service.impactMetrics();
        timer.stop();
        if (round > 0) snapshots.add(timer.elapsedMicroseconds);
        expect(result.textsEvaluated, round + 1);
        expect(result.textsFlagged, round + 1);
        expect(result.textsRedacted, round + 1);
        expect(result.redactionsPerformed, round + 1);
        timer
          ..reset()
          ..start();
        final json = jsonEncode(await service.exportImpactMetrics());
        timer.stop();
        if (round > 0) exports.add(timer.elapsedMicroseconds);
        expect(json == jsonEncode(result), isTrue);
      }
      snapshots.sort();
      exports.sort();
      debugPrint(
        jsonEncode({
          'runs': 100,
          'impactP50Us': snapshots[49],
          'impactP95Us': snapshots[94],
          'impactExportP50Us': exports[49],
          'impactExportP95Us': exports[94],
        }),
      );
    } finally {
      await service.close();
    }
  });
}
