part of '../ondevice_guard.dart';

/// A rule is only a declaration. Rust validates it and makes every decision.
final class GuardPackRule {
  GuardPackRule({
    required String id,
    required String detector,
    required GuardAction onMatch,
    bool requiredCoverage = true,
    GuardUnavailable onUnavailable = GuardUnavailable.needsReview,
    List<String> allowlist = const [],
    String? pattern,
  }) : _value = {
         'id': id,
         'detector': detector,
         'onMatch': onMatch.name,
         'required': requiredCoverage,
         'onUnavailable': onUnavailable.name,
         'allowlist': List<String>.unmodifiable(allowlist),
         'pattern': ?pattern,
       };

  GuardPackRule.customRegex({
    required String id,
    required String pattern,
    required GuardAction onMatch,
    List<String> allowlist = const [],
  }) : this(
         id: id,
         detector: GuardDetectors.customRegexV1,
         pattern: pattern,
         onMatch: onMatch,
         allowlist: allowlist,
       );

  final Map<String, Object> _value;
}

/// Pinned official reference or a local data-only definition.
final class GuardPack {
  const GuardPack.ref(this.id) : _includes = const [], _rules = null;

  GuardPack.define({
    required String id,
    required int version,
    List<GuardPack> includes = const [],
    List<GuardPackRule> rules = const [],
  }) : id = '$id@$version',
       _includes = List.unmodifiable(includes),
       _rules = List.unmodifiable(rules);

  final String id;
  final List<GuardPack> _includes;
  final List<GuardPackRule>? _rules;
}

/// Immutable, composable v2 policy. Keep the document private.
final class GuardPlan {
  GuardPlan.compose(
    List<GuardPack> packs, {
    this.id = 'default',
    this.version = '1',
  }) : _packs = List.unmodifiable(packs),
       _excluded = const [],
       _changes = const [];

  GuardPlan._(
    GuardPlan base, {
    List<GuardPack>? packs,
    List<String>? exclude,
    List<Map<String, String>>? overrides,
  }) : id = base.id,
       version = base.version,
       _packs = packs ?? base._packs,
       _excluded = exclude ?? base._excluded,
       _changes = overrides ?? base._changes;

  final String id;
  final String version;
  final List<GuardPack> _packs;
  final List<String> _excluded;
  final List<Map<String, String>> _changes;

  GuardPlan include(GuardPack pack) =>
      GuardPlan._(this, packs: [..._packs, pack]);
  GuardPlan exclude(String detector) =>
      GuardPlan._(this, exclude: [..._excluded, detector]);
  GuardPlan configure(
    String detector, {
    GuardAction? onMatch,
    GuardUnavailable? onUnavailable,
  }) => GuardPlan._(
    this,
    overrides: [
      ..._changes,
      {
        'detector': detector,
        if (onMatch != null) 'onMatch': onMatch.name,
        if (onUnavailable != null) 'onUnavailable': onUnavailable.name,
      },
    ],
  );

  String document({List<GuardPack> mandatory = const []}) {
    final definitions = <String, Map<String, Object>>{};
    final visited = <GuardPack>{};
    void collect(GuardPack pack, int depth) {
      if (!visited.add(pack)) return;
      if (depth > 16 || visited.length > 256) {
        throw PlatformException(code: 'ResourceLimit');
      }
      final rules = pack._rules;
      if (rules == null) return;
      final definition = <String, Object>{
        'id': pack.id,
        'includes': pack._includes.map((p) => p.id).toList(),
        'rules': rules.map((r) => r._value).toList(),
      };
      if (definitions.containsKey(pack.id) &&
          jsonEncode(definitions[pack.id]) != jsonEncode(definition)) {
        throw PlatformException(code: 'InvalidPolicy');
      }
      definitions[pack.id] = definition;
      for (final dep in pack._includes) {
        collect(dep, depth + 1);
      }
    }

    for (final pack in [...mandatory, ..._packs]) {
      collect(pack, 0);
    }
    final value = jsonEncode({
      'schemaVersion': 2,
      'id': id,
      'version': version,
      'packs': _packs.map((p) => p.id).toList(),
      'mandatory': mandatory.map((p) => p.id).toList(),
      'definitions': definitions.values.toList(),
      'exclude': _excluded,
      'overrides': _changes,
    });
    if (value.length > 524288 || utf8.encode(value).length > 524288) {
      throw PlatformException(code: 'ResourceLimit');
    }
    return value;
  }
}

abstract final class GuardPolicies {
  static GuardPlan baselineV1() =>
      GuardPlan.compose([GuardPacks.baseline.supportedPiiAndSecrets.v1]);
  static GuardPlan extendedPrivacyV1() =>
      GuardPlan.compose([GuardPacks.privacy.extended.v1]);
}

enum GuardTrigger { onSubmit, onBlur, live, manual, onBlurAndSubmit }

final class GuardConfig {
  GuardConfig({
    GuardPlan? defaultPolicy,
    this.trigger = GuardTrigger.onSubmit,
    this.debounce = const Duration(milliseconds: 400),
    Map<String, GuardPlan> profiles = const {},
    List<GuardPack> mandatoryPacks = const [],
  }) : defaultPolicy = defaultPolicy ?? GuardPolicies.baselineV1(),
       profiles = Map.unmodifiable(profiles),
       mandatoryPacks = List.unmodifiable(mandatoryPacks);

  final GuardPlan defaultPolicy;
  final Map<String, GuardPlan> profiles;
  final List<GuardPack> mandatoryPacks;
  final GuardTrigger trigger;
  final Duration debounce;

  GuardPlan _resolve(String? profile, List<GuardPack> add) {
    var plan = profile == null ? defaultPolicy : profiles[profile];
    if (plan == null) throw PlatformException(code: 'InvalidPolicy');
    return add.fold<GuardPlan>(plan, (p, item) => p.include(item));
  }
}

/// An immutable, local decision. Never log reports, findings or caller labels.
final class GuardReport {
  GuardReport._(Map<String, dynamic> json)
    : status = GuardStatus.values.byName(json['status'] as String),
      action = GuardAction.values.byName(json['action'] as String),
      canSubmit = json['canSubmit'] == true,
      evaluationId = json['evaluationId'] as String,
      snapshotId = json['snapshotId'] as String,
      findings = _rows(json['findings']),
      coverage = _rows(json['coverage']),
      packs = List<String>.unmodifiable(json['packs'] as List),
      warnings = List<String>.unmodifiable(json['warnings'] as List);

  static List<Map<String, Object?>> _rows(dynamic rows) => List.unmodifiable(
    (rows as List).map((r) => Map<String, Object?>.unmodifiable(r as Map)),
  );
  final GuardStatus status;
  final GuardAction action;
  final String evaluationId;
  final String snapshotId;
  final bool canSubmit;
  final List<String> packs;
  final List<String> warnings;
  final List<Map<String, Object?>> findings;
  final List<Map<String, Object?>> coverage;

  static GuardReport _decode(String wire, String job, String snapshot) {
    try {
      final data = jsonDecode(wire) as Map<String, dynamic>;
      final r = GuardReport._(data);
      if (data['schemaVersion'] == 2 &&
          r.evaluationId == job &&
          r.snapshotId == snapshot &&
          (!r.canSubmit ||
              (r.status == GuardStatus.complete &&
                  r.action == GuardAction.allow &&
                  r.warnings.isEmpty &&
                  r.findings.isEmpty &&
                  r.coverage.isNotEmpty &&
                  r.coverage.every((row) => row['state'] == 'completed')))) {
        return r;
      }
    } catch (_) {
      /* Discard all untrusted payload details. */
    }
    throw PlatformException(code: 'InvalidReference');
  }
}
