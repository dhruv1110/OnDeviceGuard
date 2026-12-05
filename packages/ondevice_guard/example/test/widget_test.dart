import 'dart:async';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ondevice_guard/src/guard.g.dart';
import 'package:ondevice_guard_example/main.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  final calls = <String>[];
  final channels = <BasicMessageChannel<Object?>>[];

  void respond(String method, FutureOr<Object?> Function(Object? args) body) {
    final channel = BasicMessageChannel<Object?>(
      'dev.flutter.pigeon.ondevice_guard.GuardHostApi.$method',
      GuardHostApi.pigeonChannelCodec,
    );
    channels.add(channel);
    messenger.setMockDecodedMessageHandler<Object?>(channel, (args) async {
      calls.add(method);
      try {
        return [await body(args)];
      } on PlatformException catch (error) {
        return [error.code, error.message, error.details];
      }
    });
  }

  GuardCreated created() => GuardCreated(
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

  GuardResult completed() => GuardResult(
    evaluationId: 'job',
    snapshotId: 'snapshot',
    policyId: 'policy',
    policyVersion: '1',
    status: GuardStatus.complete,
    action: GuardAction.redact,
    findings: [],
    coverage: [],
    warnings: [],
    elapsedMicros: 1,
  );

  setUp(() {
    calls.clear();
    respond('createEngine', (_) => created());
    respond('validatePolicy', (_) => 'policy');
    respond('captureText', (_) => 'snapshot');
    respond('startText', (_) => 'job');
    respond('result', (_) => completed());
    respond('readRedactedText', (_) => '[REDACTED_PAYMENT_CARD]');
    respond('cancel', (_) => GuardCancelAck.requested);
    for (final method in [
      'releaseJob',
      'releaseSnapshot',
      'releasePolicy',
      'close',
    ]) {
      respond(method, (_) => null);
    }
  });

  tearDown(() {
    for (final channel in channels) {
      messenger.setMockDecodedMessageHandler<Object?>(channel, null);
    }
    channels.clear();
  });

  testWidgets('Shows coverage and releases every successful check', (
    tester,
  ) async {
    await tester.pumpWidget(const MyApp());
    expect(find.text('Check text'), findsOneWidget);
    expect(find.byType(TextField), findsOneWidget);
    await tester.tap(find.text('Check text'));
    await tester.pumpAndSettle();
    expect(find.textContaining('[REDACTED_PAYMENT_CARD]'), findsOneWidget);
    expect(
      calls,
      containsAllInOrder([
        'createEngine',
        'validatePolicy',
        'captureText',
        'startText',
        'result',
        'readRedactedText',
        'releaseJob',
        'releaseSnapshot',
        'releasePolicy',
      ]),
    );
    await tester.pumpWidget(const SizedBox());
    await tester.pumpAndSettle();
    expect(calls.where((method) => method == 'close'), hasLength(1));
  });

  testWidgets('Disposal during creation closes the arriving engine', (
    tester,
  ) async {
    final pending = Completer<GuardCreated>();
    respond('createEngine', (_) => pending.future);
    await tester.pumpWidget(const MyApp());
    await tester.tap(find.text('Check text'));
    await tester.pump();
    await tester.pumpWidget(const SizedBox());
    pending.complete(created());
    await tester.pumpAndSettle();
    expect(calls, ['createEngine', 'close']);
    expect(tester.takeException(), isNull);
  });

  testWidgets('Disposal during admission does not start a completion read', (
    tester,
  ) async {
    final pending = Completer<String>();
    respond('startText', (_) => pending.future);
    await tester.pumpWidget(const MyApp());
    await tester.tap(find.text('Check text'));
    await tester.pumpAndSettle();
    expect(calls, contains('startText'));
    await tester.pumpWidget(const SizedBox());
    await tester.pumpAndSettle();
    pending.complete('job');
    await tester.pumpAndSettle();
    expect(calls.where((method) => method == 'close'), hasLength(1));
    expect(calls, isNot(contains('result')));
    expect(tester.takeException(), isNull);
  });

  testWidgets('Capture failure releases its policy and permits retry', (
    tester,
  ) async {
    respond(
      'captureText',
      (_) => throw PlatformException(code: 'InputTooLarge'),
    );
    await tester.pumpWidget(const MyApp());
    await tester.tap(find.text('Check text'));
    await tester.pumpAndSettle();
    expect(find.textContaining('Check could not complete'), findsOneWidget);
    expect(calls, contains('releasePolicy'));
    expect(calls, isNot(contains('startText')));
    respond('captureText', (_) => 'snapshot');
    await tester.tap(find.text('Check text'));
    await tester.pumpAndSettle();
    expect(find.textContaining('[REDACTED_PAYMENT_CARD]'), findsOneWidget);
    expect(calls.where((method) => method == 'createEngine'), hasLength(1));
    await tester.pumpWidget(const SizedBox());
    await tester.pumpAndSettle();
  });

  testWidgets('Cleanup continues after one handle release fails', (
    tester,
  ) async {
    respond('releaseJob', (_) => throw PlatformException(code: 'Closed'));
    await tester.pumpWidget(const MyApp());
    await tester.tap(find.text('Check text'));
    await tester.pumpAndSettle();
    expect(
      calls,
      containsAllInOrder(['releaseJob', 'releaseSnapshot', 'releasePolicy']),
    );
    expect(find.textContaining('Check could not complete'), findsOneWidget);
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox());
    await tester.pumpAndSettle();
  });
}
