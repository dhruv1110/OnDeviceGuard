part of '../ondevice_guard.dart';

/// Builds a [GuardStreamConfig] with 72 KiB holdback and a 1 KiB invisible run limit.
GuardStreamConfig guardStreamConfig({
  GuardStreamEmitMode emitMode = GuardStreamEmitMode.redactInStream,
  int perPushDeadlineMs = 1000,
  int maxSessionBytes = 262144,
  int maxHoldbackBytes = 73728,
  int maxInvisibleRunBytes = 1024,
  int maxGraphemeBytes = 256,
  GuardUnboundedCustomMode unboundedCustomMode =
      GuardUnboundedCustomMode.reject,
}) => GuardStreamConfig(
  emitMode: emitMode,
  perPushDeadlineMs: perPushDeadlineMs,
  maxSessionBytes: maxSessionBytes,
  maxHoldbackBytes: maxHoldbackBytes,
  maxInvisibleRunBytes: maxInvisibleRunBytes,
  maxGraphemeBytes: maxGraphemeBytes,
  unboundedCustomMode: unboundedCustomMode,
);

/// Controls how a prompt is guarded before invoking a streaming LLM call.
enum GuardPromptMode {
  /// Fails closed if any rule matches or cannot complete (`!report.canSubmit`).
  block,

  /// Redacts matched findings (`complete/redact`) before invoking the LLM;
  /// holds on `block`, `needsReview`, `warn`, or incomplete coverage.
  redact,
}

/// Incremental or terminal event emitted by [GuardTextSessionStreaming.guardStream]
/// and [GuardServiceStreaming.guardStream].
///
/// Never log [GuardStreamChunk.text] or [GuardReport] payloads.
sealed class GuardStreamEvent {
  const GuardStreamEvent();
}

/// Confirmed safe or inline-redacted text prefix emitted from the Rust holdback window.
final class GuardStreamChunk extends GuardStreamEvent {
  /// Describes one processed output chunk and the remaining holdback.
  const GuardStreamChunk({
    required this.text,
    required this.withheldUtf8,
    required this.emittedUtf8,
    required this.findingsCount,
  });

  /// Processed output ready for this step, possibly empty.
  final String text;

  /// Number of original bytes still pending a safe boundary.
  final int withheldUtf8;

  /// Cumulative original byte position advanced by the stream.
  final int emittedUtf8;

  /// Cumulative number of confirmed findings.
  final int findingsCount;

  @override
  String toString() =>
      'GuardStreamChunk(withheldUtf8: $withheldUtf8, emittedUtf8: $emittedUtf8, '
      'findingsCount: $findingsCount)';
}

/// Terminal hold event. Upstream LLM token streaming is canceled automatically.
///
/// Check [hadPartialOutput] when running in [GuardStreamEmitMode.redactInStream]
/// to decide whether the UI should revoke or replace previously rendered chunks.
final class GuardStreamHeld extends GuardStreamEvent {
  /// Indicates a terminal hold, possibly after earlier output.
  const GuardStreamHeld({required this.report, required this.hadPartialOutput});

  /// Terminal stream decision with coverage for the processed input.
  final GuardReport report;

  /// Whether any output has already been emitted.
  final bool hadPartialOutput;

  @override
  String toString() =>
      'GuardStreamHeld(status: ${report.status.name}, '
      'action: ${report.action.name}, hadPartialOutput: $hadPartialOutput)';
}

/// Terminal completion event emitted after all buffered holdback bytes are flushed.
final class GuardStreamCompleted extends GuardStreamEvent {
  /// Indicates normal end of stream with its final report.
  const GuardStreamCompleted({
    required this.report,
    required this.hadPartialOutput,
  });

  /// Terminal stream decision with coverage for the processed input.
  final GuardReport report;

  /// Whether any output has already been emitted.
  final bool hadPartialOutput;

  @override
  String toString() =>
      'GuardStreamCompleted(status: ${report.status.name}, '
      'action: ${report.action.name}, hadPartialOutput: $hadPartialOutput)';
}

/// Low-level handle to a Rust-owned bounded streaming evaluation session.
///
/// Always call [release] when finished (or use [GuardTextSessionStreaming.guardStream]
/// which manages lifecycle and upstream cancellation automatically).
final class GuardStreamSession {
  GuardStreamSession._(this._owner, this.id);

  final OnDeviceGuard _owner;

  /// Opaque reference to this native stream.
  final String id;
  Future<void>? _released;

  void _check() {
    if (_released != null) {
      throw const GuardException(GuardErrorCode.releasedReference);
    }
  }

  /// Pushes arbitrary UTF-8 bytes across token boundaries.
  Future<GuardStreamStep> pushUtf8(Uint8List bytes) => _guardCall(() {
    _check();
    _owner._checkOpen();
    return _owner._api.pushStreamUtf8(_owner._id, id, bytes);
  });

  /// Encodes [chunk] as UTF-8 and pushes it into the streaming session.
  Future<GuardStreamStep> pushText(String chunk) =>
      pushUtf8(Uint8List.fromList(utf8.encode(chunk)));

  /// Finalizes the stream, flushing any remaining safe tail and returning terminal metadata.
  Future<GuardStreamFinal> finish() => _guardCall(() {
    _check();
    _owner._checkOpen();
    return _owner._api.finishStream(_owner._id, id);
  });

  /// Competes with terminal completion, latching a canceled hold and zeroizing buffers.
  Future<GuardCancelAck> cancel() => _guardCall(() {
    _check();
    return _owner._api.cancelStream(_owner._id, id);
  });

  /// Idempotently invalidates future operations and zeroizes retained buffers.
  Future<void> release() => _released ??= _guardCall(
    () => _owner._closing ?? _owner._api.releaseStream(_owner._id, id),
  );
}

/// Guards incremental text using this session's compiled rules.
extension GuardTextSessionStreaming on GuardTextSession {
  /// Opens a low-level [GuardStreamSession] backed by this session's compiled policy.
  Future<GuardStreamSession> startStream({GuardStreamConfig? config}) async {
    _ensure();
    return _guard.startStream(_policy, config: config);
  }

  /// Wraps an upstream LLM token stream through the Rust dynamic holdback engine.
  ///
  /// Rapid token chunks are coalesced in Dart over [batchInterval] (default 20 ms)
  /// or when buffered UTF-8 exceeds [batchFlushBytes] before crossing Pigeon as
  /// raw UTF-8 [Uint8List] bytes. On a terminal [GuardStreamHeld] or downstream
  /// subscription cancellation, the upstream subscription is canceled immediately
  /// and native buffers are released.
  Stream<GuardStreamEvent> guardStream(
    Stream<String> tokens, {
    GuardStreamConfig? config,
    Duration batchInterval = const Duration(milliseconds: 20),
    int batchFlushBytes = 512,
  }) {
    late final StreamController<GuardStreamEvent> controller;
    StreamSubscription<String>? upstream;
    GuardStreamSession? session;
    Timer? flushTimer;
    final pending = BytesBuilder(copy: false);
    var upstreamDone = false;
    var finished = false;
    var flushing = false;
    var flushRequested = false;
    var downstreamCanceled = false;
    var emittedAny = false;

    Future<void> teardown({bool cancelNative = false}) async {
      flushTimer?.cancel();
      flushTimer = null;
      pending.clear();
      final sub = upstream;
      upstream = null;
      if (sub != null) {
        try {
          await sub.cancel();
        } catch (_) {
          /* Upstream cancel errors must not prevent native buffer release. */
        }
      }
      final s = session;
      session = null;
      if (s != null) {
        if (cancelNative) {
          try {
            await s.cancel();
          } catch (_) {
            /* Cancellation may lose to terminal completion. */
          }
        }
        try {
          await s.release();
        } catch (_) {
          /* Release is best-effort during teardown. */
        }
      }
    }

    Future<void> completeWithError(Object error, StackTrace stack) async {
      if (finished) return;
      finished = true;
      await teardown(cancelNative: true);
      if (!controller.isClosed) {
        controller.addError(_mapGuardError(error), stack);
        await controller.close();
      }
    }

    Future<void> drain() async {
      if (flushing || finished || downstreamCanceled) return;
      flushing = true;
      try {
        while (!finished && !downstreamCanceled) {
          flushRequested = false;
          final s = session;
          if (s == null) return;
          if (pending.isNotEmpty) {
            final bytes = pending.takeBytes();
            final step = await s.pushUtf8(bytes);
            if (finished || downstreamCanceled) return;
            if (step.held) {
              final rawJson = step.reportJson;
              if (rawJson == null) {
                throw const GuardException(GuardErrorCode.invalidReference);
              }
              final report = GuardReport._decode(rawJson, s.id, s.id);
              finished = true;
              await teardown();
              if (!controller.isClosed) {
                controller.add(
                  GuardStreamHeld(
                    report: report,
                    hadPartialOutput: step.hadPartialOutput || emittedAny,
                  ),
                );
                await controller.close();
              }
              return;
            }
            if (step.text.isNotEmpty) {
              emittedAny = true;
              if (!controller.isClosed) {
                controller.add(
                  GuardStreamChunk(
                    text: step.text,
                    withheldUtf8: step.withheldUtf8,
                    emittedUtf8: step.emittedUtf8,
                    findingsCount: step.findingsCount,
                  ),
                );
              }
            }
          }
          if (upstreamDone && pending.isEmpty) {
            final fin = await s.finish();
            if (finished || downstreamCanceled) return;
            final report = GuardReport._decode(fin.reportJson, s.id, s.id);
            finished = true;
            await teardown();
            if (!controller.isClosed) {
              if (fin.held) {
                controller.add(
                  GuardStreamHeld(
                    report: report,
                    hadPartialOutput: fin.hadPartialOutput || emittedAny,
                  ),
                );
              } else {
                if (fin.emittedText.isNotEmpty) {
                  emittedAny = true;
                  controller.add(
                    GuardStreamChunk(
                      text: fin.emittedText,
                      withheldUtf8: 0,
                      emittedUtf8: 0,
                      findingsCount: report.findings.length,
                    ),
                  );
                }
                controller.add(
                  GuardStreamCompleted(
                    report: report,
                    hadPartialOutput: fin.hadPartialOutput || emittedAny,
                  ),
                );
              }
              await controller.close();
            }
            return;
          }
          if (!flushRequested && pending.isEmpty) {
            break;
          }
        }
      } catch (error, stack) {
        await completeWithError(error, stack);
      } finally {
        flushing = false;
        if (!finished &&
            !downstreamCanceled &&
            (flushRequested || upstreamDone)) {
          unawaited(drain());
        }
      }
    }

    void triggerFlush() {
      flushTimer?.cancel();
      flushTimer = null;
      flushRequested = true;
      unawaited(drain());
    }

    controller = StreamController<GuardStreamEvent>(
      onListen: () {
        unawaited(() async {
          try {
            session = await startStream(config: config);
            if (downstreamCanceled || finished) {
              await teardown(cancelNative: true);
              return;
            }
            upstream = tokens.listen(
              (chunk) {
                if (finished || downstreamCanceled) return;
                if (chunk.isNotEmpty) {
                  pending.add(utf8.encode(chunk));
                }
                if (batchInterval <= Duration.zero ||
                    pending.length >= batchFlushBytes) {
                  triggerFlush();
                } else {
                  flushTimer ??= Timer(batchInterval, triggerFlush);
                }
              },
              onError: (Object error, StackTrace stack) {
                unawaited(completeWithError(error, stack));
              },
              onDone: () {
                upstreamDone = true;
                triggerFlush();
              },
              cancelOnError: true,
            );
          } catch (error, stack) {
            await completeWithError(error, stack);
          }
        }());
      },
      onPause: () => upstream?.pause(),
      onResume: () => upstream?.resume(),
      onCancel: () async {
        downstreamCanceled = true;
        finished = true;
        await teardown(cancelNative: true);
      },
    );
    return controller.stream;
  }

  /// Guards an outgoing [prompt] according to [promptMode] and streams the LLM's
  /// response through [guardStream]. Never invokes [invoke] if the prompt fails
  /// the policy check.
  Stream<GuardStreamEvent> guardLlmCall({
    required String prompt,
    required Stream<String> Function(String safePrompt) invoke,
    GuardPromptMode promptMode = GuardPromptMode.redact,
    GuardStreamConfig? config,
    Duration batchInterval = const Duration(milliseconds: 20),
    int batchFlushBytes = 512,
  }) async* {
    final String safePrompt;
    switch (promptMode) {
      case GuardPromptMode.block:
        final report = await evaluate(prompt);
        if (!report.canSubmit) {
          yield GuardStreamHeld(report: report, hadPartialOutput: false);
          return;
        }
        safePrompt = prompt;
      case GuardPromptMode.redact:
        final redaction = await redact(prompt);
        if (redaction.report.canSubmit) {
          safePrompt = prompt;
        } else if (redaction.redactedText != null) {
          safePrompt = redaction.redactedText!;
        } else {
          yield GuardStreamHeld(
            report: redaction.report,
            hadPartialOutput: false,
          );
          return;
        }
    }
    yield* guardStream(
      invoke(safePrompt),
      config: config,
      batchInterval: batchInterval,
      batchFlushBytes: batchFlushBytes,
    );
  }
}

/// Checks a stream using the service's configured profiles.
extension GuardServiceStreaming on GuardService {
  /// Wraps an upstream LLM token stream under the resolved policy.
  ///
  /// Executes outside [GuardService]'s form check queue so streaming responses
  /// never stall concurrent form validations.
  Stream<GuardStreamEvent> guardStream(
    Stream<String> tokens, {
    String? profile,
    List<GuardPack> add = const [],
    GuardStreamConfig? config,
    Duration batchInterval = const Duration(milliseconds: 20),
    int batchFlushBytes = 512,
  }) async* {
    if (_closed) throw const GuardException(GuardErrorCode.closed);
    final plan = this.config._resolve(profile, add);
    if (_fake != null) {
      final buffer = StringBuffer();
      var emitted = false;
      await for (final chunk in tokens) {
        if (_closed) throw const GuardException(GuardErrorCode.canceled);
        buffer.write(chunk);
        if (chunk.isNotEmpty) {
          emitted = true;
          yield GuardStreamChunk(
            text: chunk,
            withheldUtf8: 0,
            emittedUtf8: utf8.encode(buffer.toString()).length,
            findingsCount: 0,
          );
        }
      }
      final report = await _runFakeEvaluate(buffer.toString(), plan);
      _emitMetrics(report);
      if (report.canSubmit ||
          (report.status == GuardStatus.complete &&
              report.action == GuardAction.warn)) {
        yield GuardStreamCompleted(report: report, hadPartialOutput: emitted);
      } else {
        yield GuardStreamHeld(report: report, hadPartialOutput: emitted);
      }
      return;
    }
    final session = await _session(plan);
    await for (final event in session.guardStream(
      tokens,
      config: config,
      batchInterval: batchInterval,
      batchFlushBytes: batchFlushBytes,
    )) {
      if (event is GuardStreamHeld) {
        _emitMetrics(event.report);
      } else if (event is GuardStreamCompleted) {
        _emitMetrics(event.report);
      }
      yield event;
    }
  }

  /// Guards an outgoing [prompt] under the resolved policy and streams the LLM's
  /// response through [guardStream].
  Stream<GuardStreamEvent> guardLlmCall({
    required String prompt,
    required Stream<String> Function(String safePrompt) invoke,
    String? profile,
    List<GuardPack> add = const [],
    GuardPromptMode promptMode = GuardPromptMode.redact,
    GuardStreamConfig? config,
    Duration batchInterval = const Duration(milliseconds: 20),
    int batchFlushBytes = 512,
  }) async* {
    final String safePrompt;
    switch (promptMode) {
      case GuardPromptMode.block:
        final report = await evaluate(prompt, profile: profile, add: add);
        if (!report.canSubmit) {
          yield GuardStreamHeld(report: report, hadPartialOutput: false);
          return;
        }
        safePrompt = prompt;
      case GuardPromptMode.redact:
        final redaction = await redact(prompt, profile: profile, add: add);
        if (redaction.report.canSubmit) {
          safePrompt = prompt;
        } else if (redaction.redactedText != null) {
          safePrompt = redaction.redactedText!;
        } else {
          yield GuardStreamHeld(
            report: redaction.report,
            hadPartialOutput: false,
          );
          return;
        }
    }
    yield* guardStream(
      invoke(safePrompt),
      profile: profile,
      add: add,
      config: config,
      batchInterval: batchInterval,
      batchFlushBytes: batchFlushBytes,
    );
  }
}
