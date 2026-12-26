import 'dart:async';

import 'package:flutter/material.dart';
import 'package:ondevice_guard/ondevice_guard.dart';

import '../../models/catalog_lookup.dart';

class ServiceSuiteScreen extends StatefulWidget {
  const ServiceSuiteScreen({super.key});

  @override
  State<ServiceSuiteScreen> createState() => _ServiceSuiteScreenState();
}

class _ServiceSuiteScreenState extends State<ServiceSuiteScreen> {
  final _single = TextEditingController(text: 'Email demo@example.invalid');
  final _fieldA = TextEditingController(text: 'Order 42');
  final _fieldB = TextEditingController(text: 'Card 4111 1111 1111 1111');

  GuardService? _service;
  bool _busy = false;
  String _verdict =
      'Run protect(), redact(), or submitFields() to inspect non-form callbacks.';
  String _detail = '';
  final List<String> _metricsLog = [];

  Future<GuardService?> _ensureService() async {
    if (_service != null) return _service;
    final created = await GuardService.create(
      config: GuardConfig(
        mandatoryPacks: [GuardPacks.credentials.all.v1],
        profiles: {
          'support': GuardPlan.compose([
            GuardPacks.contact.all.v1,
            GuardPacks.financial.all.v1,
          ]),
          'financial': GuardPlan.compose([GuardPacks.financial.all.v1]),
        },
      ),
      onEvaluation: (m) {
        if (!mounted) return;
        setState(() {
          _metricsLog.insert(
            0,
            '${m.status.name}/${m.action.name} · ${m.findingCount} hit(s) · '
            'scan ${formatMicros(m.elapsedMicros)} · queue ${formatMicros(m.queueWaitMicros)}',
          );
          if (_metricsLog.length > 8) _metricsLog.removeLast();
        });
      },
    );
    if (!mounted) {
      await created.close();
      return null;
    }
    return _service = created;
  }

  Future<void> _runProtect() async {
    if (_busy) return;
    setState(() => _busy = true);
    final sw = Stopwatch()..start();
    try {
      final svc = await _ensureService();
      if (svc == null) return;
      var invoked = false;
      final guarded = svc.protect((_) => invoked = true, profile: 'support');
      final ok = await guarded(_single.text);
      sw.stop();
      if (mounted) {
        setState(() {
          _verdict = ok && invoked
              ? 'PASSED · protect() invoked callback (${formatMicros(sw.elapsedMicroseconds)})'
              : 'HELD · protect() skipped callback (${formatMicros(sw.elapsedMicroseconds)})';
          _detail =
              'Profile: support (contact + financial + mandatory credentials)';
        });
      }
    } on GuardException catch (e) {
      if (mounted) setState(() => _verdict = 'GuardException: ${e.code.name}');
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _runRedact() async {
    if (_busy) return;
    setState(() => _busy = true);
    try {
      final svc = await _ensureService();
      if (svc == null) return;
      final res = await svc.redact(_single.text, profile: 'support');
      if (mounted) {
        setState(() {
          _verdict =
              'service.redact() → ${res.report.status.name}/${res.report.action.name} '
              '(${formatMicros(res.report.elapsedMicros)})';
          _detail = res.redactedText != null
              ? 'Redacted: ${res.redactedText}'
              : 'No redacted copy (requires complete/redact).';
        });
      }
    } on GuardException catch (e) {
      if (mounted) setState(() => _verdict = 'GuardException: ${e.code.name}');
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _runSubmitFields() async {
    if (_busy) return;
    setState(() => _busy = true);
    final sw = Stopwatch()..start();
    try {
      final svc = await _ensureService();
      if (svc == null) return;
      var count = 0;
      final ok = await svc.submitFields(
        values: {'reference': _fieldA.text, 'details': _fieldB.text},
        expectedFields: const {'reference', 'details'},
        defaultProfile: 'support',
        overrides: const {'reference': 'financial'},
        onReady: (checked) => count = checked.length,
      );
      sw.stop();
      if (mounted) {
        setState(() {
          _verdict = ok
              ? 'PASSED · submitFields() passed $count entries (${formatMicros(sw.elapsedMicroseconds)})'
              : 'HELD · submitFields() blocked batch (${formatMicros(sw.elapsedMicroseconds)})';
          _detail = 'reference → financial override; details → support default';
        });
      }
    } on GuardException catch (e) {
      if (mounted) setState(() => _verdict = 'GuardException: ${e.code.name}');
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _runSessionBatch() async {
    if (_busy) return;
    setState(() => _busy = true);
    final fields = {'reference': _fieldA.text, 'details': _fieldB.text};
    const expected = {'reference', 'details'};
    try {
      final engine = await OnDeviceGuard.create();
      try {
        final session = await engine.createTextSession(
          GuardPlan.compose([
            GuardPacks.credentials.all.v1,
            GuardPacks.contact.all.v1,
            GuardPacks.financial.all.v1,
          ]),
        );
        try {
          var callbacks = 0;
          final missing = await session.submitFields(
            values: const {'reference': 'Order'},
            expectedFields: expected,
            onReady: (_) {
              callbacks++;
            },
          );
          final accepted = await session.submitFields(
            values: fields,
            expectedFields: expected,
            onReady: (_) {
              callbacks++;
            },
          );
          if (mounted) {
            setState(() {
              _verdict = missing || callbacks != (accepted ? 1 : 0)
                  ? 'Unexpected callback'
                  : accepted
                  ? 'PASSED · Both fields approved'
                  : 'HELD · No callback';
              _detail =
                  'One session checks both fields and a missing-field control.';
            });
          }
        } finally {
          await session.close();
        }
      } finally {
        await engine.close();
      }
    } on GuardException catch (e) {
      if (mounted) setState(() => _verdict = 'HELD · ${e.code.name}');
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _readDiagnostics() async {
    final svc = await _ensureService();
    if (svc == null) return;
    final d = await svc.diagnostics();
    if (mounted) {
      setState(() {
        _verdict = 'GuardService.diagnostics() (core ${d.coreVersion})';
        _detail =
            'completed=${d.completedEvaluations} · totalTime=${formatMicros(d.totalExecutionMicros)}\n'
            'retainedSnapshots=${d.retainedSnapshots} · retainedBytes=${d.retainedInputBytes} · closing=${d.closing}';
      });
    }
  }

  @override
  void dispose() {
    _single.dispose();
    _fieldA.dispose();
    _fieldB.dispose();
    final svc = _service;
    if (svc != null) {
      unawaited(svc.close().catchError((_) {}));
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Scaffold(
      appBar: AppBar(title: const Text('GuardService Callbacks')),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: [
          Card(
            margin: EdgeInsets.zero,
            child: Padding(
              padding: const EdgeInsets.all(12),
              child: Text(
                'Tests non-form background save/send paths via GuardService.protect(), redact(), and submitFields() with live GuardEvaluationMetrics.',
                style: TextStyle(fontSize: 12, color: scheme.onSurfaceVariant),
              ),
            ),
          ),
          const SizedBox(height: 12),
          TextField(
            controller: _single,
            decoration: const InputDecoration(
              labelText: 'Single value (protect / redact)',
              border: OutlineInputBorder(),
            ),
          ),
          const SizedBox(height: 8),
          Row(
            children: [
              Expanded(
                child: FilledButton(
                  onPressed: _busy ? null : _runProtect,
                  child: const Text('protect()'),
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: FilledButton.tonal(
                  onPressed: _busy ? null : _runRedact,
                  child: const Text('redact()'),
                ),
              ),
              const SizedBox(width: 8),
              OutlinedButton(
                onPressed: _busy ? null : _readDiagnostics,
                child: const Text('Diag'),
              ),
            ],
          ),
          const Divider(height: 24),
          TextField(
            controller: _fieldA,
            decoration: const InputDecoration(
              labelText: 'Batch field "reference" (override: financial)',
              border: OutlineInputBorder(),
            ),
          ),
          const SizedBox(height: 8),
          TextField(
            controller: _fieldB,
            decoration: const InputDecoration(
              labelText: 'Batch field "details" (default: support)',
              border: OutlineInputBorder(),
            ),
          ),
          const SizedBox(height: 8),
          FilledButton(
            onPressed: _busy ? null : _runSubmitFields,
            child: const Text('Run service with field profiles'),
          ),
          OutlinedButton(
            onPressed: _busy ? null : _runSessionBatch,
            child: const Text('Run session with one policy'),
          ),
          const SizedBox(height: 12),
          Card(
            margin: EdgeInsets.zero,
            child: Padding(
              padding: const EdgeInsets.all(12),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    _verdict,
                    style: const TextStyle(fontWeight: FontWeight.w600),
                  ),
                  if (_detail.isNotEmpty) ...[
                    const SizedBox(height: 4),
                    SelectableText(
                      _detail,
                      style: const TextStyle(fontSize: 12),
                    ),
                  ],
                ],
              ),
            ),
          ),
          if (_metricsLog.isNotEmpty) ...[
            const SizedBox(height: 12),
            Text(
              'RECENT GUARD EVALUATION METRICS',
              style: TextStyle(
                fontSize: 11,
                fontWeight: FontWeight.w700,
                color: scheme.onSurfaceVariant,
              ),
            ),
            const SizedBox(height: 6),
            for (final item in _metricsLog)
              Padding(
                padding: const EdgeInsets.only(bottom: 4),
                child: Text(
                  '• $item',
                  style: const TextStyle(fontFamily: 'monospace', fontSize: 11),
                ),
              ),
          ],
        ],
      ),
    );
  }
}
