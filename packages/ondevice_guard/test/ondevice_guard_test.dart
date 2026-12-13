import 'dart:async';
import 'dart:convert';
import 'package:flutter/material.dart';
import 'package:flutter/foundation.dart' show kDebugMode;
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ondevice_guard/ondevice_guard.dart';
import 'package:ondevice_guard/src/guard.g.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  final calls = <String>[];
  void respond(String method, FutureOr<Object?> Function(Object? args) fn) {
    final channel = BasicMessageChannel<Object?>(
      'dev.flutter.pigeon.ondevice_guard.GuardHostApi.$method',
      GuardHostApi.pigeonChannelCodec,
    );
    messenger.setMockDecodedMessageHandler<Object?>(channel, (args) async {
      calls.add(method);
      return [await fn(args)];
    });
  }

  setUp(() {
    calls.clear();
    respond('createEngine', (args) {
      expect((args as List)[1], kDebugMode);
      return GuardCreated(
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
      );
    });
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
  String report({String action = 'allow', String job = 'job'}) => jsonEncode({
    'schemaVersion': 2,
    'evaluationId': job,
    'snapshotId': 'snapshot',
    'status': 'complete',
    'action': action,
    'canSubmit': action == 'allow',
    'warnings': [],
    'findings': [],
    'coverage': [
      {'state': 'completed'},
    ],
    'packs': ['contact.all@1'],
  });

  test(
    'Named sends share plans, release each check and hold redactions',
    () async {
      respond('compilePlan', (args) {
        final doc = jsonDecode((args as List)[1] as String);
        expect(doc['mandatory'], ['identity.india@1']);
        expect(doc['packs'], ['contact.all@1']);
        return 'p';
      });
      respond('captureText', (_) => 'snapshot');
      respond('packReport', (_) => report());
      final service = await GuardService.create(
        config: GuardConfig(
          profiles: {
            'post': GuardPlan.compose([GuardPacks.contact.all.v1]),
          },
          mandatoryPacks: [GuardPacks.identity.india.v1],
        ),
      );
      final sent = <String>[];
      final send = service.protect(sent.add, profile: 'post');
      expect(await send('first'), isTrue);
      respond('packReport', (_) => report(action: 'redact'));
      expect(await send('second'), isFalse);
      expect(sent, ['first']);
      expect(calls.where((name) => name == 'compilePlan'), hasLength(1));
      expect(calls.where((name) => name == 'releaseJob'), hasLength(2));
      expect(calls, isNot(contains('readRedactedText')));
      respond('packReport', (_) => report(job: 'stale'));
      await expectLater(send('third'), throwsA(isA<PlatformException>()));
      expect(sent, ['first']);
      await service.close();
      expect(calls.sublist(calls.length - 2), ['releasePolicy', 'close']);
    },
  );

  testWidgets(
    'Declared fields inherit the form profile and hold edits during submission',
    (tester) async {
      final pending = Completer<String>();
      respond('captureText', (_) => 'snapshot');
      respond('compilePlan', (_) => 'p');
      respond('packReport', (_) => pending.future);
      respond('cancel', (_) => GuardCancelAck.alreadyTerminal);
      final subject = TextEditingController(text: 'original');
      late GuardFormController form;
      final sent = <Map<String, String>>[];
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: GuardScope(
              config: GuardConfig(
                profiles: {
                  'post': GuardPlan.compose([GuardPacks.contact.all.v1]),
                },
              ),
              child: GuardForm(
                defaultProfile: 'post',
                expectedFields: const {'subject', 'message'},
                builder: (context, value) {
                  form = value;
                  return Column(
                    children: [
                      TextField(controller: subject).guarded(name: 'subject'),
                      const GuardedTextFormField(
                        name: 'message',
                        initialValue: 'body',
                      ),
                    ],
                  );
                },
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(calls, isNot(contains('captureText')));
      final first = form.submit(onReady: sent.add);
      await tester.pump();
      expect(await form.submit(onReady: sent.add), isFalse);
      subject.text = 'changed';
      pending.complete(report());
      await tester.pumpAndSettle();
      expect(await first, isFalse);
      expect(sent, isEmpty);
      respond('packReport', (_) => report(action: 'redact'));
      final held = form.submit(onReady: sent.add);
      await tester.pumpAndSettle();
      expect(await held, isFalse);
      expect(subject.text, 'changed');
      expect(sent, isEmpty);
      subject.text = 'revised';
      respond('packReport', (_) => report());
      final approved = form.submit(onReady: sent.add);
      await tester.pumpAndSettle();
      expect(await approved, isTrue);
      expect(sent.single, {'subject': 'revised', 'message': 'body'});
      await tester.pumpWidget(const SizedBox.shrink());
      await tester.pumpAndSettle();
      subject.dispose();
    },
  );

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
  test('Oversized text is rejected before channel serialization', () async {
    final guard = await OnDeviceGuard.create();
    await expectLater(
      guard.captureText('x' * 262145),
      throwsA(
        isA<PlatformException>().having((e) => e.code, 'code', 'InputTooLarge'),
      ),
    );
    expect(calls.contains('captureText'), false);
    await guard.close();
  });
  test('Oversized policy is rejected before native conversion', () async {
    final guard = await OnDeviceGuard.create();
    final rule = supportedPiiAndSecretsPolicy().rules.first;
    await expectLater(
      guard.validatePolicy(
        GuardPolicy(id: 'large', version: '1', rules: List.filled(65, rule)),
      ),
      throwsA(
        isA<PlatformException>().having((e) => e.code, 'code', 'InvalidPolicy'),
      ),
    );
    expect(calls.contains('validatePolicy'), false);
    await guard.close();
  });
  test('Bundled third-party notices are available offline', () async {
    final text = await OnDeviceGuard.thirdPartyNotices();
    expect(text, contains('OnDeviceGuard third-party notices'));
    expect(text, contains('MPL-2.0'));
    expect(text, contains('Covered source:'));
  });
}
