part of '../ondevice_guard.dart';

/// A managed check releases the underlying evaluation after reading its single
/// terminal result.
final class GuardCheck {
  GuardCheck._(this._job, String snapshot, void Function() done) {
    result = _finish(snapshot, done);
  }
  final GuardEvaluation _job;

  /// Opaque native job reference valid for the lifetime of this check.
  String get id => _job.id;

  /// Terminal report, shared across waiters. Native resources release automatically.
  late final Future<GuardReport> result;
  bool _finished = false;

  /// Requests cooperative cancellation and reports if completion already won.
  Future<GuardCancelAck> cancel() async {
    if (_finished) return GuardCancelAck.alreadyTerminal;
    return _job.cancel();
  }

  Future<GuardReport> _finish(String snapshot, void Function() done) async {
    try {
      final owner = _job._owner;
      final wire = await _guardCall(() => owner._api.packReport(owner._id, id));
      return GuardReport._decode(wire, id, snapshot);
    } finally {
      _finished = true;
      try {
        await _job.release();
      } finally {
        done();
      }
    }
  }
}

/// Discovers supported packs and compiles reusable text sessions.
extension GuardPlanApi on OnDeviceGuard {
  /// Reads the native inventory of supported detector and pack revisions.
  Future<Map<String, dynamic>> packCatalog() => _guardCall(() async {
    _checkOpen();
    return jsonDecode(await _api.packCatalog(_id)) as Map<String, dynamic>;
  });

  /// Compiles a plan into a reusable session. Close the session when finished.
  Future<GuardTextSession> createTextSession(GuardPlan plan) =>
      _compileDocument(plan.document());

  Future<GuardTextSession> _compileDocument(String document) =>
      _guardCall(() async {
        _checkOpen();
        final policy = GuardValidatedPolicy._(
          this,
          await _api.compilePlan(_id, document),
        );
        if (_closing != null) {
          await policy.release();
          throw const GuardException(GuardErrorCode.closed);
        }
        return GuardTextSession._(this, policy);
      });
}

/// Reusable policy on a caller-owned engine. Closing cancels and drains jobs.
final class GuardTextSession {
  GuardTextSession._(this._guard, this._policy);
  final OnDeviceGuard _guard;
  final GuardValidatedPolicy _policy;
  final _jobs = <GuardCheck>{};
  final _pending = <Future<GuardCheck>>{};
  final _rawJobs = <Completer<void>, GuardEvaluation?>{};
  Future<void>? _closing;
  bool _closed = false;
  bool get _idle => _pending.isEmpty && _jobs.isEmpty && _rawJobs.isEmpty;

  void _ensure() {
    if (_closed || _guard._closing != null) {
      throw const GuardException(GuardErrorCode.closed);
    }
  }

  /// Returns the resolved rule descriptions. These can contain caller labels.
  Future<Map<String, dynamic>> describe() => _guardCall(() async {
    _ensure();
    return jsonDecode(await _guard._api.describePlan(_guard._id, _policy._id))
        as Map<String, dynamic>;
  });

  /// Admits a managed evaluation with an independently cancellable handle.
  Future<GuardCheck> start(String text) => _start(text, false);

  Future<GuardCheck> _start(String text, bool preview) async {
    _ensure();
    if (_pending.length + _jobs.length + _rawJobs.length >= 64) {
      throw const GuardException(GuardErrorCode.busy);
    }
    final pending = _admit(text, preview);
    _pending.add(pending);
    try {
      return await pending;
    } finally {
      _pending.remove(pending);
    }
  }

  Future<GuardCheck> _admit(String text, bool preview) async {
    final snapshot = await _guard.captureText(text);
    GuardEvaluation? job;
    try {
      try {
        _ensure();
        job = await _guard._startText(snapshot, _policy, preview);
      } finally {
        await snapshot.release();
      }
      _ensure();
      late final GuardCheck check;
      check = GuardCheck._(job, snapshot.id, () => _jobs.remove(check));
      _jobs.add(check);
      return check;
    } catch (_) {
      await job?.release();
      rethrow;
    }
  }

  /// Checks a captured copy and returns its terminal report without sending it.
  Future<GuardReport> evaluate(String text) async => (await start(text)).result;

  // Reserve before the first await. Closing must drain captures and releases,
  // including jobs that have not received a native ID yet.
  Future<T> _withManagedJob<T>(
    String text,
    Future<T> Function(GuardEvaluation job, String snapshotId) read,
  ) async {
    _ensure();
    if (_pending.length + _jobs.length + _rawJobs.length >= 64) {
      throw const GuardException(GuardErrorCode.busy);
    }
    final drained = Completer<void>();
    _rawJobs[drained] = null;
    GuardEvaluation? job;
    late final T value;
    try {
      final snapshot = await _guard.captureText(text);
      try {
        _ensure();
        job = await _guard.startText(snapshot, _policy);
        _rawJobs[drained] = job;
      } finally {
        await snapshot.release();
      }
      _ensure();
      value = await read(job, snapshot.id);
    } finally {
      try {
        await job?.release();
      } finally {
        _rawJobs.remove(drained);
        drained.complete();
      }
    }
    _ensure();
    return value;
  }

  /// Reads an artifact only on complete/redact and releases the native handle
  /// before returning. Closing the session revokes outstanding reads.
  Future<GuardRedactionResult> redact(String text) => _withManagedJob(text, (
    job,
    snapshotId,
  ) async {
    final wire = await _guardCall(
      () => _guard._api.packReport(_guard._id, job.id),
    );
    final report = GuardReport._decode(wire, job.id, snapshotId);
    _ensure();
    String? redactedText;
    if (report.status == GuardStatus.complete &&
        report.action == GuardAction.redact) {
      redactedText = await job.readRedactedText();
    }
    return GuardRedactionResult._(report: report, redactedText: redactedText);
  });

  /// Checks each independent value using this session's plan. Trusted field
  /// names are metadata. Only the immutable, fully checked form reaches onReady.
  Future<bool> submitFields({
    required Map<String, String> values,
    Set<String>? expectedFields,
    required FutureOr<void> Function(Map<String, String>) onReady,
  }) async {
    _ensure();
    final captured = _captureFields(values, _guard._maxInputBytes, 1048576);
    if (!_matchesFields(captured, expectedFields)) return false;
    for (final text in captured.values) {
      if (!(await evaluate(text)).canSubmit) return false;
    }
    _ensure();
    await onReady(captured);
    return true;
  }

  /// Calls the supplied handler only for an approved and current snapshot.
  Future<bool> submit({
    required String text,
    required FutureOr<void> Function(String) onReady,
  }) async {
    final report = await evaluate(text);
    _ensure();
    if (!report.canSubmit) return false;
    await onReady(text);
    return true;
  }

  /// Cancels outstanding checks and releases the compiled policy.
  Future<void> close() => _closing ??= _close();
  Future<void> _close() async {
    _closed = true;
    for (final pending in _pending.toList()) {
      try {
        await pending;
      } catch (_) {
        /* Admission owns its error and cleanup. */
      }
    }
    try {
      await Future.wait([
        ..._jobs.toList().map((job) async {
          try {
            await job.cancel();
          } finally {
            try {
              await job.result;
            } catch (_) {
              /* Original reader receives failure. */
            }
          }
        }),
        ..._rawJobs.entries.toList().map((entry) async {
          try {
            await entry.value?.cancel();
          } catch (_) {
            /* Original reader receives failure. */
          }
          await entry.key.future;
        }),
      ]);
    } finally {
      await _policy.release();
    }
  }
}

bool _matchesFields(Map<String, String> values, Set<String>? expected) =>
    expected == null ||
    (expected.length == values.length && expected.every(values.containsKey));

Map<String, String> _captureFields(
  Map<String, String> input,
  int maxInputBytes,
  int maxBatchBytes, {
  bool utf8Names = true,
}) {
  if (input.isEmpty || input.length > 512) {
    throw const GuardException(
      GuardErrorCode.resourceLimit,
      reason: 'fieldCountQuota',
    );
  }
  var bytes = 0;
  final captured = <String, String>{};
  for (final entry in input.entries) {
    if (captured.length >= 512 || captured.containsKey(entry.key)) {
      throw const GuardException(
        GuardErrorCode.resourceLimit,
        reason: 'fieldCountQuota',
      );
    }
    if (entry.key.isEmpty ||
        entry.key.length > 128 ||
        (utf8Names && _validateUtf16AndCountUtf8Bytes(entry.key, 512) > 128)) {
      throw const GuardException(
        GuardErrorCode.invalidConfiguration,
        reason: 'invalidFieldName',
      );
    }
    captured[entry.key] = entry.value;
    bytes += _validateUtf16AndCountUtf8Bytes(entry.value, maxInputBytes);
    if (bytes > maxBatchBytes) {
      throw const GuardException(
        GuardErrorCode.resourceLimit,
        reason: 'batchBytesQuota',
      );
    }
  }
  if (captured.isEmpty || captured.length != input.length) {
    throw const GuardException(GuardErrorCode.invalidReference);
  }
  return Map<String, String>.unmodifiable(captured);
}

typedef _CheckOutcome = ({GuardReport report, GuardRedactionResult? redaction});

final class _QueuedCheck {
  _QueuedCheck(
    this.plan,
    this.text,
    this.utf8Bytes,
    this.current,
    this.onStart,
    this.redact,
  );
  final GuardPlan plan;
  final String text;
  final int utf8Bytes;
  final bool Function()? current;
  final void Function(GuardCheck)? onStart;
  final bool redact;
  final done = Completer<_CheckOutcome>();
}

final class _FakeDelegate {
  _FakeDelegate({this.onEvaluate, this.onRedact});
  final FutureOr<GuardReport> Function(String text, GuardPlan plan)? onEvaluate;
  final FutureOr<GuardRedactionResult> Function(String text, GuardPlan plan)?
  onRedact;
}

/// Application-scoped coordinator. One worker-facing check at a time.
/// Save/send checks take priority over queued advisory feedback.
final class GuardService {
  GuardService._(
    this._guard,
    this.config,
    this._maxInputBytes,
    this._maxBatchBytes,
    this._onEvaluation,
    this._fake,
  );

  /// Initializes a managed engine and optional in-process metrics callback.
  static Future<GuardService> create({
    GuardConfig? config,
    GuardLimits? limits,
    bool showDeveloperNotice = true,
    void Function(GuardEvaluationMetrics)? onEvaluation,
  }) async {
    final safeLimits = _cloneLimits(limits);
    final guard = await OnDeviceGuard.create(
      limits: safeLimits,
      showDeveloperNotice: showDeveloperNotice,
    );
    return GuardService._(
      guard,
      config ?? GuardConfig(),
      guard._maxInputBytes,
      safeLimits?.maxRetainedBytes ?? 1048576,
      onEvaluation,
      null,
    );
  }

  @internal
  factory GuardService.internalFake({
    required GuardConfig config,
    GuardLimits? limits,
    FutureOr<GuardReport> Function(String text, GuardPlan plan)? onEvaluate,
    FutureOr<GuardRedactionResult> Function(String text, GuardPlan plan)?
    onRedact,
    void Function(GuardEvaluationMetrics)? onEvaluation,
  }) {
    if (kReleaseMode) {
      throw UnsupportedError('FakeGuardService cannot be used in release.');
    }
    final safeLimits = _cloneLimits(limits);
    return GuardService._(
      null,
      config,
      safeLimits?.maxInputBytes ?? 262144,
      safeLimits?.maxRetainedBytes ?? 1048576,
      onEvaluation,
      _FakeDelegate(onEvaluate: onEvaluate, onRedact: onRedact),
    );
  }

  final OnDeviceGuard? _guard;
  final _FakeDelegate? _fake;

  /// Default checks, profiles and trigger settings for this service.
  final GuardConfig config;
  final int _maxInputBytes;
  final int _maxBatchBytes;
  void Function(GuardEvaluationMetrics)? _onEvaluation;
  final _cache = <String, Future<GuardTextSession>>{};
  final _submissions = <_QueuedCheck>[];
  final _previews = <_QueuedCheck>[];
  Future<void>? _running;
  Future<void>? _closing;
  bool _closed = false;
  GuardCheck? _active;
  GuardTextSession? _redacting;
  int _waitingBytes = 0;

  /// Updates the local evaluation-metrics callback without recreating the engine.
  void setOnEvaluation(void Function(GuardEvaluationMetrics)? callback) {
    _onEvaluation = callback;
  }

  void _emitMetrics(GuardReport report) {
    final cb = _onEvaluation;
    if (cb == null) return;
    try {
      cb(report._metrics());
    } catch (_) {
      /* Never let an observer callback disrupt fail-closed evaluation. */
    }
  }

  Future<GuardTextSession> _session(GuardPlan plan) async {
    if (_closed) throw const GuardException(GuardErrorCode.closed);
    final guard = _guard;
    if (guard == null) {
      throw const GuardException(GuardErrorCode.unsupportedCapability);
    }
    final key = plan.document(mandatory: config.mandatoryPacks);
    final cached = _cache.remove(key);
    if (cached != null) {
      _cache[key] = cached;
      return cached;
    }
    // Only the serialized coordinator acquires cached sessions.
    if (_cache.length >= 16) {
      final first = _cache.keys.first;
      final old = await _cache[first]!;
      if (!old._idle) throw const GuardException(GuardErrorCode.busy);
      _cache.remove(first);
      await old.close();
    }
    final created = guard._compileDocument(key);
    _cache[key] = created;
    try {
      return await created;
    } catch (_) {
      _cache.remove(key);
      rethrow;
    }
  }

  GuardPlan _resolve(String? profile, List<GuardPack> add, bool exempt) {
    if (!exempt) return config._resolve(profile, add);
    if (profile != null || add.isNotEmpty || config.mandatoryPacks.isEmpty) {
      throw const GuardException(
        GuardErrorCode.invalidPolicy,
        reason: 'invalidExemption',
      );
    }
    return GuardPlan.compose(const []);
  }

  /// Checks a captured copy and returns its terminal report without sending it.
  Future<GuardReport> evaluate(
    String text, {
    String? profile,
    List<GuardPack> add = const [],
  }) => _schedule(text, config._resolve(profile, add));

  /// Evaluates [text] under the resolved v2 pack policy and returns a redacted
  /// copy strictly when `report.status == GuardStatus.complete && report.action == GuardAction.redact`.
  Future<GuardRedactionResult> redact(
    String text, {
    String? profile,
    List<GuardPack> add = const [],
  }) => _redactPlan(text, config._resolve(profile, add));

  Future<GuardRedactionResult> _redactPlan(String text, GuardPlan plan) async =>
      (await _enqueue(text, plan, redact: true)).redaction!;

  Future<GuardRedactionResult> _runFakeRedact(
    String text,
    GuardPlan plan,
  ) async {
    final callback = _fake!.onRedact;
    if (callback != null) return callback(text, plan);
    final report = await _runFakeEvaluate(text, plan);
    return GuardRedactionResult._(
      report: report,
      redactedText:
          report.status == GuardStatus.complete &&
              report.action == GuardAction.redact
          ? '[REDACTED]'
          : null,
    );
  }

  Future<GuardReport> _runFakeEvaluate(String text, GuardPlan plan) async {
    final fake = _fake!;
    if (fake.onEvaluate != null) {
      return await fake.onEvaluate!(text, plan);
    }
    return GuardReport.internalFake(
      evaluationId: 'fake-eval',
      snapshotId: 'fake-snap',
      policyId: plan.id,
      policyVersion: plan.version,
      status: GuardStatus.complete,
      action: GuardAction.allow,
      canSubmit: true,
      packs: const ['baseline.supportedPiiAndSecrets@v1'],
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
      elapsedMicros: 1,
      queueWaitMicros: 0,
    );
  }

  Future<GuardReport> _schedule(
    String text,
    GuardPlan plan, {
    bool preview = false,
    bool Function()? current,
    void Function(GuardCheck)? onStart,
  }) async => (await _enqueue(
    text,
    plan,
    preview: preview,
    current: current,
    onStart: onStart,
  )).report;

  Future<_CheckOutcome> _enqueue(
    String text,
    GuardPlan plan, {
    bool preview = false,
    bool redact = false,
    bool Function()? current,
    void Function(GuardCheck)? onStart,
  }) async {
    if (_closed) throw const GuardException(GuardErrorCode.closed);
    final bytes = _validateUtf16AndCountUtf8Bytes(text, _maxInputBytes);
    if (_previews.length + _submissions.length >= 32 ||
        bytes + _waitingBytes > _maxBatchBytes) {
      throw const GuardException(GuardErrorCode.busy);
    }
    final item = _QueuedCheck(plan, text, bytes, current, onStart, redact);
    _waitingBytes += bytes;
    (preview ? _previews : _submissions).add(item);
    _running ??= Future.microtask(_pump);
    return item.done.future;
  }

  Future<void> _pump() async {
    try {
      while (_submissions.isNotEmpty || _previews.isNotEmpty) {
        final preview = _submissions.isEmpty;
        final item = (preview ? _previews : _submissions).removeAt(0);
        _waitingBytes -= item.utf8Bytes;
        bool stale() => _closed || item.current?.call() == false;
        try {
          if (stale()) throw const GuardException(GuardErrorCode.canceled);
          final GuardReport report;
          GuardRedactionResult? redaction;
          if (item.redact) {
            if (_fake != null) {
              redaction = await _runFakeRedact(item.text, item.plan);
            } else {
              final session = await _session(item.plan);
              if (stale()) throw const GuardException(GuardErrorCode.canceled);
              _redacting = session;
              redaction = await session.redact(item.text);
            }
            report = redaction.report;
          } else if (_fake != null) {
            report = await _runFakeEvaluate(item.text, item.plan);
          } else {
            final session = await _session(item.plan);
            if (stale()) throw const GuardException(GuardErrorCode.canceled);
            final job = await session._start(item.text, preview);
            _active = job;
            item.onStart?.call(job);
            if (stale()) unawaited(_cancelQuietly(job));
            report = await job.result;
          }
          if (stale()) throw const GuardException(GuardErrorCode.canceled);
          _emitMetrics(report);
          if (stale()) throw const GuardException(GuardErrorCode.canceled);
          item.done.complete((report: report, redaction: redaction));
        } catch (e, stack) {
          item.done.completeError(_mapGuardError(e), stack);
        } finally {
          _active = null;
          _redacting = null;
        }
      }
    } finally {
      _running = null;
    }
  }

  /// Calls the supplied handler only for an approved and current snapshot.
  Future<bool> submit({
    required String text,
    String? profile,
    required FutureOr<void> Function(String) onReady,
  }) async {
    final r = await evaluate(text, profile: profile);
    if (_closed || !r.canSubmit) return false;
    await onReady(text);
    return true;
  }

  /// Wraps a callback so it receives only an approved original snapshot.
  Future<bool> Function(String) protect(
    FutureOr<void> Function(String) callback, {
    String? profile,
  }) =>
      (text) => submit(text: text, profile: profile, onReady: callback);

  /// Checks the captured fields and invokes the handler only when all pass.
  Future<bool> submitFields({
    required Map<String, String> values,
    Set<String>? expectedFields,
    String? defaultProfile,
    Map<String, String> overrides = const {},
    required FutureOr<void> Function(Map<String, String>) onReady,
  }) async {
    if (overrides.keys.any((k) => !values.containsKey(k))) {
      throw const GuardException(
        GuardErrorCode.invalidPolicy,
        reason: 'overrideTargetNotSelected',
      );
    }
    final captured = _capture(values);
    if (!_matchesFields(captured, expectedFields)) return false;
    final selected = Map<String, String>.of(overrides);
    for (final field in captured.entries) {
      final report = await evaluate(
        field.value,
        profile: selected[field.key] ?? defaultProfile,
      );
      if (!report.canSubmit) return false;
    }
    if (_closed ||
        values.length != captured.length ||
        captured.entries.any((e) => values[e.key] != e.value)) {
      return false;
    }
    await onReady(captured);
    return true;
  }

  Map<String, String> _capture(Map<String, String> input) =>
      _captureFields(input, _maxInputBytes, _maxBatchBytes, utf8Names: false);

  /// Returns the locally resolved rules, including mandatory packs. Keep private.
  Future<Map<String, dynamic>> describePolicy(GuardPlan plan) async {
    final guard = _guard;
    if (guard == null) {
      return {
        'schemaVersion': 2,
        'id': plan.id,
        'version': plan.version,
        'packs': const <String>[],
        'rules': const <Map<String, dynamic>>[],
      };
    }
    final session = await guard._compileDocument(
      plan.document(mandatory: config.mandatoryPacks),
    );
    try {
      return await session.describe();
    } finally {
      await session.close();
    }
  }

  /// Compares resolved rules without evaluating any user input.
  Future<({Set<String> added, Set<String> removed, Set<String> changed})>
  comparePolicies(GuardPlan current, GuardPlan proposed) async {
    Future<Map<String, String>> rules(GuardPlan plan) async {
      final info = await describePolicy(plan);
      return {
        for (final r in info['rules'] as List) r['id'] as String: jsonEncode(r),
      };
    }

    final a = await rules(current), b = await rules(proposed);
    return (
      added: b.keys.toSet().difference(a.keys.toSet()),
      removed: a.keys.toSet().difference(b.keys.toSet()),
      changed: a.keys.where((k) => b.containsKey(k) && a[k] != b[k]).toSet(),
    );
  }

  /// Reads the native inventory of supported detector and pack revisions.
  Future<Map<String, dynamic>> packCatalog() {
    final guard = _guard;
    if (guard == null) {
      return Future.value(const {
        'schemaVersion': 2,
        'detectors': <Object>[],
        'packs': <Object>[],
      });
    }
    return guard.packCatalog();
  }

  /// Reads local counts for this service. Synthetic test services have no native counters.
  Future<GuardImpactMetrics> impactMetrics() async {
    if (_closed) throw const GuardException(GuardErrorCode.closed);
    final guard = _guard;
    if (guard == null) {
      throw const GuardException(GuardErrorCode.unsupportedCapability);
    }
    return guard.impactMetrics();
  }

  /// Returns a content-free JSON object without persisting or transmitting it.
  Future<Map<String, Object>> exportImpactMetrics() async =>
      (await impactMetrics()).toJson();

  /// Samples service engine utilization independently of impact counts.
  Future<GuardDiagnostics> diagnostics() {
    final guard = _guard;
    if (guard == null) {
      return Future.value(
        GuardDiagnostics(
          schemaVersion: 2,
          coreVersion: 'fake',
          profile: 'strictLocal',
          completedEvaluations: 0,
          totalExecutionMicros: 0,
          retainedInputBytes: 0,
          retainedSnapshots: 0,
          closing: _closed,
        ),
      );
    }
    return guard.diagnostics();
  }

  /// Exports an allowlisted, strictly content-free JSON diagnostics bundle (PRD FR-6).
  Future<Map<String, Object?>> exportDiagnosticsBundle() {
    final guard = _guard;
    if (guard == null) {
      return Future.value(
        Map<String, Object?>.unmodifiable({
          'schemaVersion': 1,
          'coreVersion': 'fake',
          'profile': 'strictLocal',
          'capabilities': const {
            'schemaVersion': 1,
            'models': true,
            'ocr': false,
            'images': false,
            'streaming': true,
          },
          'diagnostics': {
            'schemaVersion': 2,
            'completedEvaluations': 0,
            'totalExecutionMicros': 0,
            'closing': _closed,
          },
        }),
      );
    }
    return guard.exportDiagnosticsBundle();
  }

  /// Stops admissions, drains in-flight work and closes owned resources.
  Future<void> close() => _closing ??= _close();

  Future<void> _close() async {
    _closed = true;
    final active = _active;
    if (active != null) await _cancelQuietly(active);
    try {
      try {
        await _redacting?.close();
      } finally {
        await _running;
        await Future.wait(_cache.values.map((f) async => (await f).close()));
      }
    } finally {
      _cache.clear();
      await _guard?.close();
    }
  }
}

Future<void> _cancelQuietly(GuardCheck check) async {
  try {
    await check.cancel();
  } catch (_) {
    /* Stale results are discarded even if cancellation lost. */
  }
}
