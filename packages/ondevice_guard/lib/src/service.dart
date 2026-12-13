part of '../ondevice_guard.dart';

/// A managed check releases the underlying evaluation after reading its single
/// terminal result. Use the low-level API for explicit artifact export.
final class GuardCheck {
  GuardCheck._(this._job, String snapshot, void Function() done) {
    result = _finish(snapshot, done);
  }
  final GuardEvaluation _job;
  String get id => _job.id;
  late final Future<GuardReport> result;
  bool _finished = false;

  Future<GuardCancelAck> cancel() async {
    if (_finished) return GuardCancelAck.alreadyTerminal;
    return _job.cancel();
  }

  Future<GuardReport> _finish(String snapshot, void Function() done) async {
    try {
      final owner = _job._owner;
      final wire = await owner._api.packReport(owner._id, id);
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

extension GuardPlanApi on OnDeviceGuard {
  Future<Map<String, dynamic>> packCatalog() async {
    _checkOpen();
    return jsonDecode(await _api.packCatalog(_id)) as Map<String, dynamic>;
  }

  Future<GuardTextSession> createTextSession(GuardPlan plan) =>
      _compileDocument(plan.document());

  Future<GuardTextSession> _compileDocument(String document) async {
    _checkOpen();
    final policy = GuardValidatedPolicy._(
      this,
      await _api.compilePlan(_id, document),
    );
    if (_closing != null) {
      await policy.release();
      throw PlatformException(code: 'Closed');
    }
    return GuardTextSession._(this, policy);
  }
}

/// Reusable policy on a caller-owned engine. Closing cancels and drains jobs.
final class GuardTextSession {
  GuardTextSession._(this._guard, this._policy);
  final OnDeviceGuard _guard;
  final GuardValidatedPolicy _policy;
  final _jobs = <GuardCheck>{};
  final _pending = <Future<GuardCheck>>{};
  Future<void>? _closing;
  bool _closed = false;
  bool get _idle => _pending.isEmpty && _jobs.isEmpty;
  void _ensure() {
    if (_closed || _guard._closing != null) {
      throw PlatformException(code: 'Closed');
    }
  }

  Future<Map<String, dynamic>> describe() async {
    _ensure();
    return jsonDecode(await _guard._api.describePlan(_guard._id, _policy._id))
        as Map<String, dynamic>;
  }

  Future<GuardCheck> start(String text) async {
    _ensure();
    if (_pending.length + _jobs.length >= 64) {
      throw PlatformException(code: 'Busy');
    }
    final pending = _admit(text);
    _pending.add(pending);
    try {
      return await pending;
    } finally {
      _pending.remove(pending);
    }
  }

  Future<GuardCheck> _admit(String text) async {
    final snapshot = await _guard.captureText(text);
    GuardEvaluation? job;
    try {
      try {
        _ensure();
        job = await _guard.startText(snapshot, _policy);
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

  Future<GuardReport> evaluate(String text) async => (await start(text)).result;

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
      await Future.wait(
        _jobs.toList().map((job) async {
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
      );
    } finally {
      await _policy.release();
    }
  }
}

final class _QueuedCheck {
  _QueuedCheck(this.plan, this.text, this.current, this.onStart);
  final GuardPlan plan;
  final String text;
  final bool Function()? current;
  final void Function(GuardCheck)? onStart;
  final done = Completer<GuardReport>();
}

/// Application-scoped coordinator. One worker-facing check at a time.
/// Save/send checks take priority over queued advisory feedback.
final class GuardService {
  GuardService._(this._guard, this.config, this._maxBatchBytes);
  static Future<GuardService> create({
    GuardConfig? config,
    GuardLimits? limits,
  }) async => GuardService._(
    await OnDeviceGuard.create(limits: limits),
    config ?? GuardConfig(),
    limits?.maxRetainedBytes ?? 1048576,
  );

  final OnDeviceGuard _guard;
  final GuardConfig config;
  final int _maxBatchBytes;
  final _cache = <String, Future<GuardTextSession>>{};
  final _submissions = <_QueuedCheck>[];
  final _previews = <_QueuedCheck>[];
  Future<void>? _running;
  Future<void>? _closing;
  bool _closed = false;
  GuardCheck? _active;
  int _waitingBytes = 0;

  Future<GuardTextSession> _session(GuardPlan plan) async {
    if (_closed) throw PlatformException(code: 'Closed');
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
      if (!old._idle) throw PlatformException(code: 'Busy');
      _cache.remove(first);
      await old.close();
    }
    final created = _guard._compileDocument(key);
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
      throw PlatformException(code: 'InvalidPolicy');
    }
    return GuardPlan.compose(const []);
  }

  Future<GuardReport> evaluate(
    String text, {
    String? profile,
    List<GuardPack> add = const [],
  }) => _schedule(text, config._resolve(profile, add));

  Future<GuardReport> _schedule(
    String text,
    GuardPlan plan, {
    bool preview = false,
    bool Function()? current,
    void Function(GuardCheck)? onStart,
  }) async {
    if (_closed) throw PlatformException(code: 'Closed');
    if (text.length > _guard._maxInputBytes) {
      throw PlatformException(code: 'InputTooLarge');
    }
    final bytes = utf8.encode(text).length;
    if (bytes > _guard._maxInputBytes) {
      throw PlatformException(code: 'InputTooLarge');
    }
    if (_previews.length + _submissions.length >= 32 ||
        bytes + _waitingBytes > _maxBatchBytes) {
      throw PlatformException(code: 'Busy');
    }
    final item = _QueuedCheck(plan, text, current, onStart);
    _waitingBytes += bytes;
    (preview ? _previews : _submissions).add(item);
    _running ??= Future.microtask(_pump);
    return item.done.future;
  }

  Future<void> _pump() async {
    try {
      while (_submissions.isNotEmpty || _previews.isNotEmpty) {
        final item = (_submissions.isEmpty ? _previews : _submissions).removeAt(
          0,
        );
        _waitingBytes -= utf8.encode(item.text).length;
        bool stale() => _closed || item.current?.call() == false;
        try {
          if (stale()) throw PlatformException(code: 'Canceled');
          final session = await _session(item.plan);
          if (stale()) throw PlatformException(code: 'Canceled');
          final job = await session.start(item.text);
          _active = job;
          item.onStart?.call(job);
          if (stale()) unawaited(_cancelQuietly(job));
          final report = await job.result;
          if (stale()) throw PlatformException(code: 'Canceled');
          item.done.complete(report);
        } catch (e, stack) {
          item.done.completeError(e, stack);
        } finally {
          _active = null;
        }
      }
    } finally {
      _running = null;
    }
  }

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

  Future<bool> Function(String) protect(
    FutureOr<void> Function(String) callback, {
    String? profile,
  }) =>
      (text) => submit(text: text, profile: profile, onReady: callback);

  Future<bool> submitFields({
    required Map<String, String> values,
    String? defaultProfile,
    Map<String, String> overrides = const {},
    required FutureOr<void> Function(Map<String, String>) onReady,
  }) async {
    if (overrides.keys.any((k) => !values.containsKey(k))) {
      throw PlatformException(code: 'InvalidPolicy');
    }
    final captured = _capture(values);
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

  Map<String, String> _capture(Map<String, String> input) {
    if (input.isEmpty || input.length > 512) {
      throw PlatformException(code: 'ResourceLimit');
    }
    var bytes = 0;
    for (final entry in input.entries) {
      if (entry.key.isEmpty || entry.key.length > 128) {
        throw PlatformException(code: 'InvalidConfiguration');
      }
      if (entry.value.length > _guard._maxInputBytes) {
        throw PlatformException(code: 'InputTooLarge');
      }
      bytes += utf8.encode(entry.value).length;
      if (bytes > _maxBatchBytes) {
        throw PlatformException(code: 'ResourceLimit');
      }
    }
    return Map<String, String>.unmodifiable(input);
  }

  Future<Map<String, dynamic>> describePolicy(GuardPlan plan) async {
    final session = await _guard._compileDocument(
      plan.document(mandatory: config.mandatoryPacks),
    );
    try {
      return await session.describe();
    } finally {
      await session.close();
    }
  }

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

  Future<Map<String, dynamic>> packCatalog() => _guard.packCatalog();
  Future<GuardDiagnostics> diagnostics() => _guard.diagnostics();
  Future<void> close() => _closing ??= _close();

  Future<void> _close() async {
    _closed = true;
    final active = _active;
    if (active != null) await _cancelQuietly(active);
    try {
      await _running;
      await Future.wait(_cache.values.map((f) async => (await f).close()));
    } finally {
      _cache.clear();
      await _guard.close();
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
