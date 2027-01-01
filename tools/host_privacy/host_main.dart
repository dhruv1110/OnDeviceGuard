import 'dart:convert';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:ondevice_guard/ondevice_guard.dart';

void require(bool condition) {
  if (!condition) throw StateError('qualification_failed');
}

Future<void> qualify() async {
  final guard = await OnDeviceGuard.create();
  try {
    final packs =
        jsonDecode(await rootBundle.loadString('assets/contract-v2.json'))
            as Map<String, dynamic>;
    for (final c in packs['cases'] as List) {
      final session = await guard.createTextSession(
        GuardPlan.compose([GuardPack.ref(c['pack'] as String)]),
      );
      try {
        final report = await session.evaluate(c['text'] as String);
        final detectors = report.findings.map((f) => f.detector).toList();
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
    try {
      final corpus =
          jsonDecode(await rootBundle.loadString('assets/contract-v1.json'))
              as Map<String, dynamic>;
      for (final c in corpus['cases'] as List) {
        final snapshot = await guard.captureText(c['text'] as String);
        try {
          final job = await guard.startText(snapshot, policy);
          try {
            final result = await job.result;
            require(
              result.status.name == c['status'] &&
                  result.action.name == c['action'],
            );
            final actual = result.findings.map((f) => f.detector.name).toList()
              ..sort();
            final expected = (c['detectors'] as List).cast<String>()..sort();
            require(listEquals(actual, expected));
            if (c['redacted'] != null)
              require(await job.readRedactedText() == c['redacted']);
          } finally {
            await job.release();
          }
        } finally {
          await snapshot.release();
        }
      }
      final metrics = await guard.impactMetrics();
      require(metrics.textsEvaluated > 0 && metrics.textsRedacted > 0);
      require(
        jsonEncode(await guard.exportImpactMetrics()) == jsonEncode(metrics),
      );
      final snapshot = await guard.captureText('x' * 250000);
      try {
        final job = await guard.startText(snapshot, policy);
        try {
          final ack = await job.cancel();
          final result = await job.result;
          if (ack == GuardCancelAck.requested)
            require(result.status == GuardStatus.canceled);
        } finally {
          await job.release();
        }
      } finally {
        await snapshot.release();
      }
    } finally {
      await policy.release();
    }
  } finally {
    await guard.close();
  }
}

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  var passed = false;
  try {
    await qualify();
    passed = true;
  } catch (_) {
    // Never emit exception messages or synthetic input contents.
  }
  print(passed ? 'ODG_HOST_CORPUS_PASSED' : 'ODG_HOST_CORPUS_FAILED');
  runApp(
    MaterialApp(home: Scaffold(body: Text(passed ? 'Completed' : 'Failed'))),
  );
}
