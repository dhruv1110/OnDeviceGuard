import 'package:flutter/material.dart';
import 'package:ondevice_guard/ondevice_guard.dart';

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
  Future<void> check() async {
    setState(() {
      busy = true;
      output = 'Checking…';
    });
    GuardTextSnapshot? snapshot;
    GuardValidatedPolicy? policy;
    try {
      final engine = guard ??= await OnDeviceGuard.create();
      policy = await engine.validatePolicy(supportedPiiAndSecretsPolicy());
      snapshot = await engine.captureText(input.text);
      final evaluation = await engine.startText(snapshot, policy);
      job = evaluation;
      if (mounted) setState(() {});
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
      if (mounted) {
        setState(() {
          output =
              'Check could not complete. Review the input before using it.';
        });
      }
    } finally {
      await job?.release();
      job = null;
      await snapshot?.release();
      await policy?.release();
      if (mounted) {
        setState(() {
          busy = false;
        });
      }
    }
  }

  @override
  void dispose() {
    input.dispose();
    guard?.close();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: const Text('OnDeviceGuard · local text check')),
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
                onPressed: busy && job != null
                    ? () async {
                        await job?.cancel();
                      }
                    : null,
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
