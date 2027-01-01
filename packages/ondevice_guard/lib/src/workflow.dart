part of '../ondevice_guard.dart';

/// Creates bounded scopes for structured redaction and policy comparison.
extension GuardWorkflowAccess on OnDeviceGuard {
  /// Opens an independent, single-flight scope. Close it to revoke aliases.
  Future<GuardWorkflow> openWorkflow(
    GuardPlan plan, {
    GuardPlan? candidate,
    int ttlSeconds = 300,
  }) => _guardCall(() async {
    _checkOpen();
    if (ttlSeconds < 1 || ttlSeconds > 3600) {
      throw const GuardException(GuardErrorCode.invalidConfiguration);
    }
    final current = await createTextSession(plan);
    GuardTextSession? proposed;
    String? id;
    try {
      try {
        if (candidate != null) proposed = await createTextSession(candidate);
        _checkOpen();
        id = await _api.openWorkflow(
          _id,
          current._policy._id,
          proposed?._policy._id,
          ttlSeconds,
        );
      } finally {
        try {
          await proposed?.close();
        } finally {
          await current.close();
        }
      }
      _checkOpen();
      return GuardWorkflow._(this, id);
    } catch (_) {
      if (id != null && _closing == null) await _api.releaseWorkflow(_id, id);
      rethrow;
    }
  });
}

/// A deterministic scope with bounded input, alias storage and lifetime.
final class GuardWorkflow {
  GuardWorkflow._(this._guard, this._id);
  final OnDeviceGuard _guard;
  final String _id;
  Future<void>? _closing;
  bool _busy = false;

  Future<String> _run(String op, List<String> inputs) => _guardCall(() async {
    _guard._checkOpen();
    if (_closing != null) {
      throw const GuardException(GuardErrorCode.releasedReference);
    }
    if (_busy) throw const GuardException(GuardErrorCode.busy);
    if (inputs.isEmpty || inputs.length > 512) {
      throw const GuardException(GuardErrorCode.resourceLimit);
    }
    final captured = List<String>.unmodifiable(inputs);
    var remaining = _guard._maxInputBytes;
    for (final input in captured) {
      remaining -= _validateUtf16AndCountUtf8Bytes(input, remaining);
    }
    _busy = true;
    try {
      final output = await _guard._api.runWorkflow(
        _guard._id,
        _id,
        op,
        captured,
      );
      _guard._checkOpen();
      if (_closing != null) {
        throw const GuardException(GuardErrorCode.releasedReference);
      }
      return output;
    } finally {
      _busy = false;
    }
  });

  /// Returns a checked JSON document. Hold the operation on any exception.
  Future<String> protectJson(String input) => _run('json', [input]);

  /// Replaces matching spans with scoped aliases for one reversible request.
  Future<String> pseudonymize(String input) => _run('alias', [input]);

  /// Sensitive local display only. Never submit this result automatically.
  Future<String> restoreLocal(String reply) => _run('restore', [reply]);

  /// Content-free comparison with the candidate supplied at creation.
  Future<Map<String, dynamic>> compare(List<String> samples) => _guardCall(
    () async =>
        jsonDecode(await _run('compare', samples)) as Map<String, dynamic>,
  );

  /// Revokes restoration permissions and releases the local scope.
  Future<void> close() => _closing ??= _guardCall(
    () => _guard._closing ?? _guard._api.releaseWorkflow(_guard._id, _id),
  );
}
