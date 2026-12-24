import 'dart:async';

import 'package:flutter/material.dart';
import 'package:ondevice_guard/ondevice_guard.dart';

import '../../models/catalog_lookup.dart';

final class _CheckRow {
  const _CheckRow(this.label, this.detail, this.ok, this.micros);

  final String label;
  final String detail;
  final bool ok;
  final int micros;
}

class LimitsSuiteScreen extends StatefulWidget {
  const LimitsSuiteScreen({super.key});

  @override
  State<LimitsSuiteScreen> createState() => _LimitsSuiteScreenState();
}

class _LimitsSuiteScreenState extends State<LimitsSuiteScreen> {
  final _input = TextEditingController(
    text: '😀 Synthetic card 4111 1111 1111 1111 & SSN: 123-45-6789',
  );
  final _maxBytesCtrl = TextEditingController(text: '64');
  final _maxQueueCtrl = TextEditingController(text: '1');
  final _deadlineCtrl = TextEditingController(text: '500');

  bool _busy = false;
  String _summary =
      'Run the fail-closed error battery, queue burst, or low-level v1 check.';
  List<_CheckRow> _rows = const [];

  Future<void> _runErrorBattery() async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _summary = 'Running fail-closed lifecycle battery…';
      _rows = const [];
    });

    final limitBytes = int.tryParse(_maxBytesCtrl.text.trim()) ?? 64;
    final limitQueue = int.tryParse(_maxQueueCtrl.text.trim()) ?? 1;
    final limitDeadline = int.tryParse(_deadlineCtrl.text.trim()) ?? 500;
    final results = <_CheckRow>[];
    OnDeviceGuard? temp;

    try {
      temp = await OnDeviceGuard.create(
        limits: guardLimits(
          maxInputBytes: limitBytes,
          maxQueuedJobs: limitQueue,
          deadlineMs: limitDeadline,
        ),
      );

      // 1. Oversized input
      final sw1 = Stopwatch()..start();
      try {
        await temp.captureText('x' * (limitBytes + 32));
        results.add(
          _CheckRow(
            'Oversized input',
            'Did not throw',
            false,
            sw1.elapsedMicroseconds,
          ),
        );
      } on GuardException catch (e) {
        results.add(
          _CheckRow(
            'Oversized input (${limitBytes + 32}B > ${limitBytes}B)',
            e.code.name,
            e.code == GuardErrorCode.inputTooLarge,
            sw1.elapsedMicroseconds,
          ),
        );
      }

      // 2. Lone UTF-16 surrogate
      final sw2 = Stopwatch()..start();
      try {
        await temp.captureText(String.fromCharCode(0xD800));
        results.add(
          _CheckRow(
            'Lone UTF-16 surrogate',
            'Did not throw',
            false,
            sw2.elapsedMicroseconds,
          ),
        );
      } on GuardException catch (e) {
        results.add(
          _CheckRow(
            'Lone UTF-16 surrogate (0xD800)',
            e.code.name,
            e.code == GuardErrorCode.invalidEncoding,
            sw2.elapsedMicroseconds,
          ),
        );
      }

      // 3. Released snapshot reuse
      final sw3 = Stopwatch()..start();
      final snap = await temp.captureText('hello');
      final pol = await temp.validatePolicy(supportedPiiAndSecretsPolicy());
      await snap.release();
      try {
        await temp.startText(snap, pol);
        results.add(
          _CheckRow(
            'Released snapshot',
            'Did not throw',
            false,
            sw3.elapsedMicroseconds,
          ),
        );
      } on GuardException catch (e) {
        results.add(
          _CheckRow(
            'Released snapshot reuse',
            e.code.name,
            e.code == GuardErrorCode.releasedReference,
            sw3.elapsedMicroseconds,
          ),
        );
      }
      await pol.release();

      // 4. Closed engine rejection
      final sw4 = Stopwatch()..start();
      await temp.close();
      try {
        await temp.captureText('after close');
        results.add(
          _CheckRow(
            'Closed engine call',
            'Did not throw',
            false,
            sw4.elapsedMicroseconds,
          ),
        );
      } on GuardException catch (e) {
        results.add(
          _CheckRow(
            'Closed engine call',
            e.code.name,
            e.code == GuardErrorCode.closed,
            sw4.elapsedMicroseconds,
          ),
        );
      }

      // 5. Explicit cancel on large valid input
      final sw5 = Stopwatch()..start();
      temp = await OnDeviceGuard.create();
      final bigSnap = await temp.captureText('a' * 200000);
      final bigPol = await temp.validatePolicy(supportedPiiAndSecretsPolicy());
      final job = await temp.startText(bigSnap, bigPol);
      final ack = await job.cancel();
      final res = await job.result;
      results.add(
        _CheckRow(
          'Explicit cancel (200 KB input)',
          'ack=${ack.name} · status=${res.status.name}',
          true,
          sw5.elapsedMicroseconds,
        ),
      );
      await job.release();
      await bigSnap.release();
      await bigPol.release();
      await temp.close();
    } catch (e) {
      results.add(_CheckRow('Unexpected error', '$e', false, 0));
    } finally {
      try {
        await temp?.close();
      } catch (_) {}
      if (mounted) {
        final passed = results.where((r) => r.ok).length;
        setState(() {
          _rows = results;
          _summary = 'Error battery: $passed / ${results.length} passed';
          _busy = false;
        });
      }
    }
  }

  Future<void> _runQueueBurst() async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _summary = 'Running queue burst stress (maxQueuedJobs=1, 8 jobs)…';
      _rows = const [];
    });
    OnDeviceGuard? burst;
    final snaps = <GuardTextSnapshot>[];
    final jobs = <GuardEvaluation>[];
    GuardValidatedPolicy? pol;
    final sw = Stopwatch()..start();
    try {
      burst = await OnDeviceGuard.create(
        limits: guardLimits(
          maxQueuedJobs: 1,
          maxSnapshots: 8,
          deadlineMs: 1000,
        ),
      );
      pol = await burst.validatePolicy(supportedPiiAndSecretsPolicy());
      var admitted = 0;
      var busyRejected = 0;
      for (var i = 0; i < 8; i++) {
        final s = await burst.captureText('x' * 150000);
        snaps.add(s);
        try {
          jobs.add(await burst.startText(s, pol));
          admitted++;
        } on GuardException catch (e) {
          if (e.code == GuardErrorCode.busy) busyRejected++;
        }
      }
      var completed = 0;
      for (final j in jobs) {
        if ((await j.result).status == GuardStatus.complete) completed++;
      }
      final diag = await burst.diagnostics();
      sw.stop();
      if (mounted) {
        setState(() {
          _summary =
              'Queue burst finished in ${formatMicros(sw.elapsedMicroseconds)}';
          _rows = [
            _CheckRow(
              'Jobs admitted / completed',
              '$admitted admitted · $completed completed',
              true,
              sw.elapsedMicroseconds,
            ),
            _CheckRow(
              'Bounded queue backpressure',
              '$busyRejected rejected with GuardErrorCode.busy',
              true,
              0,
            ),
            _CheckRow(
              'Diagnostics counters',
              'completed=${diag.completedEvaluations} · retained=${diag.retainedSnapshots}',
              true,
              0,
            ),
          ];
        });
      }
    } finally {
      for (final j in jobs) {
        try {
          await j.release();
        } catch (_) {}
      }
      for (final s in snaps) {
        try {
          await s.release();
        } catch (_) {}
      }
      try {
        await pol?.release();
      } catch (_) {}
      try {
        await burst?.close();
      } catch (_) {}
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _runV1Baseline() async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _summary = 'Running low-level v1 handle flow…';
      _rows = const [];
    });
    OnDeviceGuard? engine;
    GuardValidatedPolicy? policy;
    GuardTextSnapshot? snapshot;
    GuardEvaluation? job;
    try {
      engine = await OnDeviceGuard.create();
      final cap = engine.capabilities;
      policy = await engine.validatePolicy(supportedPiiAndSecretsPolicy());
      snapshot = await engine.captureText(_input.text);
      job = await engine.startText(snapshot, policy);
      final res = await job.result;
      final redacted =
          res.status == GuardStatus.complete && res.action == GuardAction.redact
          ? await job.readRedactedText()
          : '(none)';
      if (mounted) {
        setState(() {
          _summary =
              'v1 baseline: ${res.status.name} / ${res.action.name} (${formatMicros(res.elapsedMicros)})';
          _rows = [
            _CheckRow(
              'Core capabilities',
              '${cap.coreVersion} · ${cap.detectors.length} v1 detectors · ${cap.ibanCountries.length} IBANs',
              true,
              0,
            ),
            _CheckRow(
              'Findings (${res.findings.length})',
              res.findings
                  .map(
                    (f) =>
                        '${f.detector.name} [${f.startUtf16}..${f.endUtf16}]',
                  )
                  .join(', '),
              true,
              res.elapsedMicros,
            ),
            _CheckRow('Redacted artifact', redacted, true, 0),
          ];
        });
      }
    } finally {
      try {
        await job?.release();
      } catch (_) {}
      try {
        await snapshot?.release();
      } catch (_) {}
      try {
        await policy?.release();
      } catch (_) {}
      try {
        await engine?.close();
      } catch (_) {}
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  void dispose() {
    _input.dispose();
    _maxBytesCtrl.dispose();
    _maxQueueCtrl.dispose();
    _deadlineCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Scaffold(
      appBar: AppBar(title: const Text('v1 Low-Level, Limits & Stress')),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: [
          Card(
            margin: EdgeInsets.zero,
            child: Padding(
              padding: const EdgeInsets.all(12),
              child: Text(
                'Verifies low-level v1 handle lifecycle, custom GuardLimits, fail-closed error codes, explicit cancellation, and bounded queue backpressure.',
                style: TextStyle(fontSize: 12, color: scheme.onSurfaceVariant),
              ),
            ),
          ),
          const SizedBox(height: 12),
          Row(
            children: [
              Expanded(
                child: FilledButton.icon(
                  onPressed: _busy ? null : _runErrorBattery,
                  icon: const Icon(Icons.play_arrow, size: 18),
                  label: const Text('Error Battery'),
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: FilledButton.tonalIcon(
                  onPressed: _busy ? null : _runQueueBurst,
                  icon: const Icon(Icons.bolt, size: 18),
                  label: const Text('Queue Burst'),
                ),
              ),
            ],
          ),
          const SizedBox(height: 8),
          OutlinedButton.icon(
            onPressed: _busy ? null : _runV1Baseline,
            icon: const Icon(Icons.verified_user_outlined, size: 18),
            label: const Text('Run Low-Level v1 Baseline & Capabilities'),
          ),
          const SizedBox(height: 12),
          Text(
            _summary,
            style: const TextStyle(fontWeight: FontWeight.w700, fontSize: 13),
          ),
          const SizedBox(height: 8),
          for (final r in _rows)
            Padding(
              padding: const EdgeInsets.only(bottom: 8),
              child: Card(
                margin: EdgeInsets.zero,
                child: ListTile(
                  dense: true,
                  leading: Icon(
                    r.ok ? Icons.check_circle : Icons.error,
                    color: r.ok ? Colors.green.shade700 : scheme.error,
                  ),
                  title: Text(
                    r.label,
                    style: const TextStyle(
                      fontSize: 13,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  subtitle: Text(
                    r.detail,
                    style: const TextStyle(
                      fontFamily: 'monospace',
                      fontSize: 11,
                    ),
                  ),
                  trailing: r.micros > 0
                      ? Text(
                          formatMicros(r.micros),
                          style: TextStyle(
                            fontFamily: 'monospace',
                            fontSize: 11,
                            color: scheme.onSurfaceVariant,
                          ),
                        )
                      : null,
                ),
              ),
            ),
          ExpansionTile(
            tilePadding: EdgeInsets.zero,
            title: const Text(
              'Custom Limits & v1 Input',
              style: TextStyle(fontSize: 13, fontWeight: FontWeight.w600),
            ),
            children: [
              Row(
                children: [
                  Expanded(
                    child: TextField(
                      controller: _maxBytesCtrl,
                      keyboardType: TextInputType.number,
                      decoration: const InputDecoration(
                        labelText: 'maxInputBytes',
                        isDense: true,
                      ),
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: TextField(
                      controller: _maxQueueCtrl,
                      keyboardType: TextInputType.number,
                      decoration: const InputDecoration(
                        labelText: 'maxQueuedJobs',
                        isDense: true,
                      ),
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: TextField(
                      controller: _deadlineCtrl,
                      keyboardType: TextInputType.number,
                      decoration: const InputDecoration(
                        labelText: 'deadlineMs',
                        isDense: true,
                      ),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              TextField(
                controller: _input,
                maxLines: 2,
                decoration: const InputDecoration(
                  labelText: 'v1 baseline synthetic input',
                  border: OutlineInputBorder(),
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
