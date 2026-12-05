import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ondevice_guard/ondevice_guard.dart';
import 'package:ondevice_guard/src/guard.g.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  final calls = <String>[];
  void respond(String method, Object? Function(Object? args) fn) {
    final channel = BasicMessageChannel<Object?>(
      'dev.flutter.pigeon.ondevice_guard.GuardHostApi.$method',
      GuardHostApi.pigeonChannelCodec,
    );
    messenger.setMockDecodedMessageHandler<Object?>(channel, (args) async {
      calls.add(method);
      return [fn(args)];
    });
  }

  setUp(() {
    calls.clear();
    respond(
      'createEngine',
      (_) => GuardCreated(
        engineId: 'engine',
        capabilities: GuardCapabilities(
          schemaVersion: 1,
          coreVersion: 'test',
          profile: 'strictLocal',
          detectors: [],
          ibanCountries: [],
          models: false,
          ocr: false,
          images: false,
          streaming: false,
        ),
      ),
    );
    respond('captureText', (args) {
      expect((args as List)[1], '😀 test'.codeUnits);
      return 'snapshot';
    });
    respond('validatePolicy', (_) => 'policy');
    respond('startText', (_) => 'job');
    respond(
      'result',
      (_) => GuardResult(
        evaluationId: 'job',
        snapshotId: 'snapshot',
        policyId: 'test',
        policyVersion: '1',
        status: GuardStatus.complete,
        action: GuardAction.redact,
        findings: [],
        coverage: [],
        warnings: [],
        elapsedMicros: 10,
      ),
    );
    respond('readRedactedText', (_) => '[REDACTED_CUSTOM]');
    for (final method in [
      'releaseSnapshot',
      'releasePolicy',
      'releaseJob',
      'close',
    ]) {
      respond(method, (_) => null);
    }
  });
  test('Typed lifecycle caches completion and cleanup', () async {
    final g = await OnDeviceGuard.create();
    final s = await g.captureText('😀 test');
    final p = await g.validatePolicy(supportedPiiAndSecretsPolicy());
    final j = await g.startText(s, p);
    final first = j.result;
    expect(identical(first, j.result), true);
    expect((await first).action, GuardAction.redact);
    expect(await j.readRedactedText(), '[REDACTED_CUSTOM]');
    await j.release();
    await j.release();
    await s.release();
    await p.release();
    await g.close();
    await g.close();
    expect(calls.where((m) => m == 'result').length, 1);
    expect(calls.where((m) => m == 'close').length, 1);
    expect(calls.where((m) => m == 'releaseJob').length, 1);
    expect(() => j.result, throwsStateError);
    expect(() => g.diagnostics(), throwsStateError);
  });
  test('References cannot cross engine instances', () async {
    final a = await OnDeviceGuard.create();
    final b = await OnDeviceGuard.create();
    final s = await a.captureText('😀 test');
    final p = await b.validatePolicy(supportedPiiAndSecretsPolicy());
    await expectLater(b.startText(s, p), throwsArgumentError);
    expect(calls.contains('startText'), false);
    await a.close();
    await b.close();
  });
  test('Cleanup after close stays local and idempotent', () async {
    final g = await OnDeviceGuard.create();
    final s = await g.captureText('😀 test');
    final p = await g.validatePolicy(supportedPiiAndSecretsPolicy());
    final j = await g.startText(s, p);
    await g.close();
    await j.release();
    await s.release();
    await p.release();
    expect(calls.where((m) => m == 'releaseJob'), isEmpty);
    expect(calls.where((m) => m == 'releaseSnapshot'), isEmpty);
    expect(calls.where((m) => m == 'releasePolicy'), isEmpty);
  });
}
