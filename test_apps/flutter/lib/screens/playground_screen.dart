import 'dart:async';

import 'package:flutter/material.dart';
import 'package:ondevice_guard/ondevice_guard.dart';

import '../models/catalog_lookup.dart';
import '../samples.dart';
import '../widgets/result_dashboard.dart';

class PlaygroundScreen extends StatefulWidget {
  const PlaygroundScreen({super.key});

  @override
  State<PlaygroundScreen> createState() => _PlaygroundScreenState();
}

class _PlaygroundScreenState extends State<PlaygroundScreen> {
  final _input = GuardedTextEditingController(
    text: syntheticSamples.first.text,
  );
  final _customPattern = TextEditingController(text: r'\bDEMO-[0-9]{4}\b');
  final _allowlistTerm = TextEditingController();

  int _selectedSample = 0;
  bool _presetExtended = true;
  bool _includeLabeledSecrets = true;
  bool _mandatoryCredentials = true;
  bool _enableCustomRegex = true;
  bool _excludeEmail = false;
  bool _overrideCard = false;
  GuardAction _overrideAction = GuardAction.block;

  OnDeviceGuard? _guard;
  Map<String, DetectorMeta> _catalog = const {};
  bool _busy = false;
  GuardReport? _report;
  String? _redacted;
  String _apiUsed = '';
  String? _submitNote;
  String? _errorBanner;

  Future<OnDeviceGuard?> _ensureGuard() async {
    if (_guard != null) return _guard;
    final created = await OnDeviceGuard.create();
    if (!mounted) {
      await created.close();
      return null;
    }
    _guard = created;
    if (_catalog.isEmpty) {
      try {
        final rawCatalog = await created.packCatalog();
        if (mounted) {
          setState(() => _catalog = indexCatalogDetectors(rawCatalog));
        }
      } catch (_) {}
    }
    return _guard;
  }

  String get _activePolicySummary {
    final parts = <String>[
      _presetExtended ? 'Extended Privacy v1' : 'Baseline v1',
      if (_includeLabeledSecrets) 'Labeled Secrets',
      if (_mandatoryCredentials) 'Mandatory Creds',
      if (_enableCustomRegex) 'Custom Regex',
      if (_excludeEmail) 'No Email',
      if (_overrideCard) 'Card→${_overrideAction.name}',
    ];
    return parts.join(' · ');
  }

  GuardPlan _buildPlan() {
    final packs = <GuardPack>[
      _presetExtended
          ? GuardPacks.privacy.extended.v1
          : GuardPacks.baseline.supportedPiiAndSecrets.v1,
      if (_includeLabeledSecrets) GuardPacks.contextual.labeledSecrets.v1,
    ];
    var plan = GuardPlan.compose(packs, id: 'playground', version: '1');

    final pattern = _customPattern.text.trim();
    if (_enableCustomRegex && pattern.isNotEmpty) {
      final allow = _allowlistTerm.text.trim();
      plan = plan.include(
        GuardPack.define(
          id: 'com.example.playground',
          version: 1,
          rules: [
            GuardPackRule.customRegex(
              id: 'custom_ticket',
              pattern: pattern,
              onMatch: _overrideAction,
              allowlist: allow.isEmpty ? const [] : [allow],
            ),
          ],
        ),
      );
    }
    if (_excludeEmail) {
      plan = plan.exclude(GuardDetectors.emailAddressV1);
    }
    if (_overrideCard) {
      plan = plan.configure(
        GuardDetectors.paymentCardV1,
        onMatch: _overrideAction,
      );
    }
    return plan;
  }

  Future<void> _run(String mode) async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _errorBanner = null;
      _submitNote = null;
    });

    GuardService? service;
    GuardTextSession? session;
    try {
      await _ensureGuard();
      if (!mounted) return;
      final plan = _buildPlan();

      if (_mandatoryCredentials) {
        service = await GuardService.create(
          config: GuardConfig(
            defaultPolicy: plan,
            mandatoryPacks: [GuardPacks.credentials.all.v1],
          ),
        );
        if (!mounted) return;
        if (mode == 'evaluate') {
          final r = await service.evaluate(_input.text);
          _apply(r, null, 'GuardService.evaluate()');
        } else if (mode == 'redact') {
          final res = await service.redact(_input.text);
          _apply(res.report, res.redactedText, 'GuardService.redact()');
        } else {
          var called = false;
          final ok = await service.submit(
            text: _input.text,
            onReady: (_) => called = true,
          );
          final r = await service.evaluate(_input.text);
          _apply(
            r,
            null,
            'GuardService.submit()',
            submitNote: ok && called ? 'callback invoked' : 'callback held',
          );
        }
      } else {
        final engine = _guard!;
        session = await engine.createTextSession(plan);
        if (!mounted) return;
        if (mode == 'evaluate') {
          final r = await session.evaluate(_input.text);
          _apply(r, null, 'GuardTextSession.evaluate()');
        } else if (mode == 'redact') {
          final res = await session.redact(_input.text);
          _apply(res.report, res.redactedText, 'GuardTextSession.redact()');
        } else {
          var called = false;
          final ok = await session.submit(
            text: _input.text,
            onReady: (_) => called = true,
          );
          final r = await session.evaluate(_input.text);
          _apply(
            r,
            null,
            'GuardTextSession.submit()',
            submitNote: ok && called ? 'callback invoked' : 'callback held',
          );
        }
      }
    } on GuardException catch (e) {
      if (mounted) {
        _input.clearFindings();
        setState(() {
          _report = null;
          _redacted = null;
          _errorBanner =
              'GuardException: ${e.code.name}${e.reason != null ? ' (${e.reason})' : ''}';
        });
      }
    } catch (_) {
      if (mounted) {
        _input.clearFindings();
        setState(() {
          _report = null;
          _redacted = null;
          _errorBanner = 'Unexpected error while running evaluation.';
        });
      }
    } finally {
      try {
        await session?.close();
      } catch (_) {}
      try {
        await service?.close();
      } catch (_) {}
      if (mounted) setState(() => _busy = false);
    }
  }

  void _apply(
    GuardReport report,
    String? redacted,
    String apiUsed, {
    String? submitNote,
  }) {
    if (!mounted) return;
    _input.setFindings(report.findings);
    setState(() {
      _report = report;
      _redacted = redacted;
      _apiUsed = apiUsed;
      _submitNote = submitNote;
    });
  }

  Future<void> _openPolicySheet() async {
    await showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      showDragHandle: true,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setSheet) {
          void update(VoidCallback fn) {
            fn();
            setSheet(() {});
            if (mounted) setState(() {});
          }

          return SafeArea(
            child: Padding(
              padding: EdgeInsets.fromLTRB(
                16,
                0,
                16,
                16 + MediaQuery.of(ctx).viewInsets.bottom,
              ),
              child: SingleChildScrollView(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Row(
                      children: [
                        const Text(
                          'Policy Configuration',
                          style: TextStyle(
                            fontSize: 16,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        const Spacer(),
                        FilledButton(
                          onPressed: () => Navigator.pop(ctx),
                          child: const Text('Done'),
                        ),
                      ],
                    ),
                    const SizedBox(height: 8),
                    SegmentedButton<bool>(
                      segments: const [
                        ButtonSegment(
                          value: true,
                          label: Text('Extended (38)'),
                        ),
                        ButtonSegment(
                          value: false,
                          label: Text('Baseline (5)'),
                        ),
                      ],
                      selected: {_presetExtended},
                      onSelectionChanged: (s) =>
                          update(() => _presetExtended = s.first),
                    ),
                    const SizedBox(height: 8),
                    SwitchListTile(
                      dense: true,
                      title: const Text('contextual.labeledSecrets@v1'),
                      subtitle: const Text('Detect labeled passwords/keys'),
                      value: _includeLabeledSecrets,
                      onChanged: (v) =>
                          update(() => _includeLabeledSecrets = v),
                    ),
                    SwitchListTile(
                      dense: true,
                      title: const Text('Mandatory credentials.all@v1'),
                      subtitle: const Text('Always enforced via GuardService'),
                      value: _mandatoryCredentials,
                      onChanged: (v) => update(() => _mandatoryCredentials = v),
                    ),
                    SwitchListTile(
                      dense: true,
                      title: const Text('Exclude emailAddress@v1'),
                      value: _excludeEmail,
                      onChanged: (v) => update(() => _excludeEmail = v),
                    ),
                    SwitchListTile(
                      dense: true,
                      title: const Text('Override paymentCard@v1 action'),
                      value: _overrideCard,
                      onChanged: (v) => update(() => _overrideCard = v),
                    ),
                    SwitchListTile(
                      dense: true,
                      title: const Text('Enable custom regex app pack'),
                      value: _enableCustomRegex,
                      onChanged: (v) => update(() => _enableCustomRegex = v),
                    ),
                    Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 12,
                        vertical: 4,
                      ),
                      child: Row(
                        children: [
                          const Text('Custom / Override Action: '),
                          const SizedBox(width: 8),
                          DropdownButton<GuardAction>(
                            value: _overrideAction,
                            items: [
                              for (final a in GuardAction.values)
                                DropdownMenuItem(value: a, child: Text(a.name)),
                            ],
                            onChanged: (v) {
                              if (v != null) update(() => _overrideAction = v);
                            },
                          ),
                        ],
                      ),
                    ),
                    if (_enableCustomRegex) ...[
                      const SizedBox(height: 6),
                      TextField(
                        controller: _customPattern,
                        decoration: const InputDecoration(
                          labelText: 'Custom Rust regex pattern',
                          border: OutlineInputBorder(),
                          isDense: true,
                        ),
                      ),
                      const SizedBox(height: 8),
                      TextField(
                        controller: _allowlistTerm,
                        decoration: const InputDecoration(
                          labelText:
                              'Optional exact allowlist term (e.g. DEMO-1234)',
                          border: OutlineInputBorder(),
                          isDense: true,
                        ),
                      ),
                    ],
                  ],
                ),
              ),
            ),
          );
        },
      ),
    );
  }

  @override
  void dispose() {
    _input.dispose();
    _customPattern.dispose();
    _allowlistTerm.dispose();
    final g = _guard;
    if (g != null) {
      unawaited(g.close().catchError((_) {}));
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final sample = syntheticSamples[_selectedSample];

    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        // 1. Compact Active Policy Bar
        Card(
          margin: EdgeInsets.zero,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
            child: Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        'Active Policy',
                        style: TextStyle(
                          fontSize: 11,
                          color: scheme.onSurfaceVariant,
                        ),
                      ),
                      Text(
                        _activePolicySummary,
                        style: const TextStyle(
                          fontSize: 13,
                          fontWeight: FontWeight.w600,
                        ),
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                      ),
                    ],
                  ),
                ),
                const SizedBox(width: 8),
                OutlinedButton.icon(
                  onPressed: _busy ? null : _openPolicySheet,
                  icon: const Icon(Icons.tune, size: 16),
                  label: const Text('Policy'),
                ),
              ],
            ),
          ),
        ),
        const SizedBox(height: 12),

        // 2. Guided Sample Selector + 1-line Hint
        SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          child: Row(
            children: [
              for (var i = 0; i < syntheticSamples.length; i++)
                Padding(
                  padding: const EdgeInsets.only(right: 6),
                  child: ChoiceChip(
                    label: Text(syntheticSamples[i].label),
                    selected: i == _selectedSample,
                    onSelected: _busy
                        ? null
                        : (_) {
                            _input.text = syntheticSamples[i].text;
                            _input.clearFindings();
                            setState(() {
                              _selectedSample = i;
                              _report = null;
                              _redacted = null;
                              _errorBanner = null;
                            });
                          },
                  ),
                ),
            ],
          ),
        ),
        const SizedBox(height: 4),
        Text(
          sample.hint,
          style: TextStyle(fontSize: 12, color: scheme.onSurfaceVariant),
        ),
        const SizedBox(height: 10),

        // 3. Input Box + Clean Primary Action Row
        TextField(
          controller: _input,
          maxLines: 4,
          enabled: !_busy,
          decoration: InputDecoration(
            labelText: 'Synthetic input (live UTF-16 highlights)',
            border: const OutlineInputBorder(),
            suffixIcon: IconButton(
              tooltip: 'Clear text',
              icon: const Icon(Icons.clear, size: 18),
              onPressed: _busy
                  ? null
                  : () {
                      _input.clear();
                      setState(() {
                        _report = null;
                        _redacted = null;
                        _errorBanner = null;
                      });
                    },
            ),
          ),
        ),
        const SizedBox(height: 10),
        Row(
          children: [
            Expanded(
              child: FilledButton(
                onPressed: _busy ? null : () => _run('redact'),
                child: Text(_busy ? 'Scanning…' : 'Redact'),
              ),
            ),
            const SizedBox(width: 8),
            Expanded(
              child: FilledButton.tonal(
                onPressed: _busy ? null : () => _run('evaluate'),
                child: const Text('Evaluate'),
              ),
            ),
            const SizedBox(width: 8),
            Expanded(
              child: OutlinedButton(
                onPressed: _busy ? null : () => _run('submit'),
                child: const Text('Submit'),
              ),
            ),
          ],
        ),
        const SizedBox(height: 14),

        // 4. Error Banner or Decluttered Result Dashboard
        if (_errorBanner != null)
          Card(
            color: scheme.errorContainer,
            margin: EdgeInsets.zero,
            child: Padding(
              padding: const EdgeInsets.all(12),
              child: Text(
                _errorBanner!,
                style: TextStyle(
                  color: scheme.onErrorContainer,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
          )
        else if (_report != null)
          ResultDashboard(
            report: _report!,
            apiUsed: _apiUsed,
            detectorCatalog: _catalog,
            redactedText: _redacted,
            submitNote: _submitNote,
            customPattern: _enableCustomRegex
                ? _customPattern.text.trim()
                : null,
            onRetry: () => _run('evaluate'),
            onRedact: () => _run('redact'),
          )
        else
          Card(
            margin: EdgeInsets.zero,
            child: Padding(
              padding: const EdgeInsets.all(14),
              child: Text(
                'Tap Redact, Evaluate, or Submit to inspect scan time, queue wait, detection algorithms, UTF-16/UTF-8 spans, and rule coverage.',
                style: TextStyle(fontSize: 13, color: scheme.onSurfaceVariant),
              ),
            ),
          ),
      ],
    );
  }
}
