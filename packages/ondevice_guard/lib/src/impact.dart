part of '../ondevice_guard.dart';

/// Immutable per-engine totals. Excludes managed previews and internal
/// workflow evaluations. Counts operations, never people or confirmed sends.
/// Read before closing the engine. No storage or network access is involved.
final class GuardImpactMetrics {
  GuardImpactMetrics._(this._counts);
  final Map<String, int> _counts;

  static const _keys = {
    'textsEvaluated',
    'textsFlagged',
    'findings',
    'warningsIssued',
    'redactDecisions',
    'blockDecisions',
    'reviewDecisions',
    'textsRedacted',
    'redactionsPerformed',
    'incompleteEvaluations',
    'canceledEvaluations',
    'failedEvaluations',
    'streamsFinished',
    'streamsHeld',
    'streamRedactions',
    'jsonDocumentsChecked',
    'jsonDocumentsRedacted',
    'jsonValuesRedacted',
    'textsPseudonymized',
  };

  static GuardImpactMetrics _decode(String raw) {
    final data = jsonDecode(raw);
    if (data is! Map ||
        data.length != 2 ||
        data['schemaVersion'] is! int ||
        data['schemaVersion'] != 1) {
      throw const GuardException(GuardErrorCode.internalFailure);
    }
    final counts = data['metrics'];
    if (counts is! Map || counts.length != _keys.length) {
      throw const GuardException(GuardErrorCode.internalFailure);
    }
    final values = <String, int>{};
    for (final key in _keys) {
      final value = counts[key];
      if (value is! int || value < 0) {
        throw const GuardException(GuardErrorCode.internalFailure);
      }
      values[key] = value;
    }
    return GuardImpactMetrics._(Map.unmodifiable(values));
  }

  /// Text evaluations with complete status, including clean results.
  int get textsEvaluated => _counts['textsEvaluated']!;

  /// Complete evaluations with at least one finding or a non-allow decision.
  int get textsFlagged => _counts['textsFlagged']!;

  /// Individual findings in complete evaluations, including overlapping rules.
  int get findings => _counts['findings']!;

  /// Complete evaluations whose final action was warn.
  int get warningsIssued => _counts['warningsIssued']!;

  /// Complete evaluations whose final action was redact, even if unread.
  int get redactDecisions => _counts['redactDecisions']!;

  /// Complete evaluations whose final action was block.
  int get blockDecisions => _counts['blockDecisions']!;

  /// Complete evaluations whose final action was needs review.
  int get reviewDecisions => _counts['reviewDecisions']!;

  /// Evaluations whose transformed copy was read successfully at least once.
  int get textsRedacted => _counts['textsRedacted']!;

  /// Merged spans replaced in those copies, counted once per evaluation.
  int get redactionsPerformed => _counts['redactionsPerformed']!;

  /// Terminal text checks with incomplete coverage or an expired deadline.
  int get incompleteEvaluations => _counts['incompleteEvaluations']!;

  /// Text checks where cancellation won before a terminal result.
  int get canceledEvaluations => _counts['canceledEvaluations']!;

  /// Text checks ending in internal failure.
  int get failedEvaluations => _counts['failedEvaluations']!;

  /// Streams that finished without a hold, counted once per stream.
  int get streamsFinished => _counts['streamsFinished']!;

  /// Streams that terminated on a hold, excluding explicit cancellation.
  int get streamsHeld => _counts['streamsHeld']!;

  /// Merged spans replaced in emitted chunks, even before a later hold.
  int get streamRedactions => _counts['streamRedactions']!;

  /// Successful JSON protection calls, including unchanged documents.
  int get jsonDocumentsChecked => _counts['jsonDocumentsChecked']!;

  /// Successful JSON calls that replaced at least one value.
  int get jsonDocumentsRedacted => _counts['jsonDocumentsRedacted']!;

  /// JSON values replaced across successful document transformations.
  int get jsonValuesRedacted => _counts['jsonValuesRedacted']!;

  /// Successful alias transformations that replaced at least one span.
  int get textsPseudonymized => _counts['textsPseudonymized']!;

  /// Returns only schema version and fixed counters, suitable for local JSON encoding.
  Map<String, Object> toJson() => {'schemaVersion': 1, 'metrics': _counts};
}
