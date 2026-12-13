import 'dart:async';
import 'package:flutter/material.dart';
import 'package:ondevice_guard/ondevice_guard.dart';
import 'guarded_form.dart';

void main() => runApp(const MyApp());

class MyApp extends StatelessWidget {
  const MyApp({super.key});
  @override
  Widget build(BuildContext context) => const MaterialApp(home: GuardDemo());
}

class GuardDemo extends StatefulWidget {
  const GuardDemo({super.key});
  @override
  State<GuardDemo> createState() => _GuardDemoState();
}

class _GuardDemoState extends State<GuardDemo> {
  final input = TextEditingController(
    text: 'Synthetic card: 4111 1111 1111 1111',
  );
  OnDeviceGuard? guard;
  GuardEvaluation? job;
  bool busy = false;
  String output = 'Checks run on this device. Nothing is submitted.';

  Future<OnDeviceGuard?> getGuard() async {
    if (guard != null) return guard;
    final created = await OnDeviceGuard.create();
    // Creation can finish after this route is removed, before dispose ever sees the engine.
    if (!mounted) {
      await created.close();
      return null;
    }
    return guard = created;
  }

  void showFailure() {
    if (!mounted) return;
    setState(() {
      output = 'Check could not complete. Review the input before using it.';
    });
  }

  Future<void> check() async {
    if (busy || !mounted) return;
    final textToCheck = input.text;
    setState(() {
      busy = true;
      output = 'Checking…';
    });
    GuardTextSnapshot? snapshot;
    GuardValidatedPolicy? policy;
    GuardEvaluation? evaluation;
    try {
      final engine = await getGuard();
      if (engine == null) return;
      policy = await engine.validatePolicy(supportedPiiAndSecretsPolicy());
      if (!mounted) return;
      snapshot = await engine.captureText(textToCheck);
      if (!mounted) return;
      evaluation = await engine.startText(snapshot, policy);
      if (!mounted) return;
      job = evaluation;
      setState(() {});
      final result = await evaluation.result;
      final text =
          result.status == GuardStatus.complete &&
              result.action == GuardAction.redact
          ? await evaluation.readRedactedText()
          : 'No redacted artifact available.';
      if (mounted) {
        setState(() {
          output = '${result.status.name} / ${result.action.name}\n$text';
        });
      }
    } catch (_) {
      showFailure();
    } finally {
      // Each acquired handle gets cleanup even if an earlier cleanup call fails.
      try {
        try {
          await evaluation?.release();
        } finally {
          try {
            await snapshot?.release();
          } finally {
            await policy?.release();
          }
        }
      } catch (_) {
        showFailure();
      } finally {
        job = null;
        if (mounted) setState(() => busy = false);
      }
    }
  }

  Future<void> closeGuard() async {
    try {
      await guard?.close();
    } catch (_) {
      // dispose cannot await or update UI. Hosts can report aggregate cleanup failures here.
    }
  }

  Future<void> cancel() async {
    try {
      await job?.cancel();
    } catch (_) {
      showFailure();
    }
  }

  @override
  void dispose() {
    input.dispose();
    unawaited(closeGuard());
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(
      title: const Text('OnDeviceGuard · local text check'),
      actions: [
        IconButton(
          tooltip: 'Try guarded form',
          icon: const Icon(Icons.edit_note),
          onPressed: () => Navigator.of(context).push(
            MaterialPageRoute<void>(builder: (_) => const GuardedFormDemo()),
          ),
        ),
      ],
    ),
    body: Padding(
      padding: const EdgeInsets.all(24),
      child: Column(
        children: [
          const Text(
            'Baseline: card candidates, selected IBAN countries, US SSN structures, GitHub PAT shapes and PEM private keys. Other sensitive data may pass.',
          ),
          TextField(controller: input, maxLines: 5, enabled: !busy),
          const SizedBox(height: 16),
          Row(
            children: [
              FilledButton(
                onPressed: busy ? null : check,
                child: const Text('Check text'),
              ),
              const SizedBox(width: 12),
              TextButton(
                onPressed: busy && job != null ? cancel : null,
                child: const Text('Cancel'),
              ),
            ],
          ),
          const SizedBox(height: 16),
          SelectableText(output),
        ],
      ),
    ),
  );
}
