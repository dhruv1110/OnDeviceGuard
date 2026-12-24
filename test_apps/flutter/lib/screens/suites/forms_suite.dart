import 'package:flutter/material.dart';
import 'package:ondevice_guard/ondevice_guard.dart';

import '../../models/catalog_lookup.dart';

class FormsSuiteScreen extends StatefulWidget {
  const FormsSuiteScreen({super.key});

  @override
  State<FormsSuiteScreen> createState() => _FormsSuiteScreenState();
}

class _FormsSuiteScreenState extends State<FormsSuiteScreen> {
  final _decoratedController = TextEditingController(
    text: 'Card 4111 1111 1111 1111',
  );
  final _externalController = TextEditingController(
    text: 'Warn check: demo@example.invalid',
  );
  final _externalFocus = FocusNode();

  String _submitStatus = 'Not submitted yet.';
  bool? _submitPassed;
  String _lastMetric = 'No form evaluations recorded yet.';

  late final GuardConfig _config = GuardConfig(
    mandatoryPacks: [GuardPacks.credentials.all.v1],
    profiles: {
      'support': GuardPlan.compose([
        GuardPacks.identity.all.v1,
        GuardPacks.financial.all.v1,
        GuardPacks.contact.all.v1,
      ]),
      'financial': GuardPlan.compose([GuardPacks.financial.all.v1]),
      'warnContact': GuardPlan.compose([
        GuardPacks.contact.all.v1,
      ]).configure(GuardDetectors.emailAddressV1, onMatch: GuardAction.warn),
    },
  );

  @override
  void dispose() {
    _decoratedController.dispose();
    _externalController.dispose();
    _externalFocus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Scaffold(
      appBar: AppBar(title: const Text('Guarded Forms & Triggers')),
      body: GuardScope(
        config: _config,
        onEvaluation: (m) {
          if (!mounted) return;
          setState(() {
            _lastMetric =
                '${m.status.name}/${m.action.name} · ${m.findingCount} hit(s) · '
                'scan ${formatMicros(m.elapsedMicros)} · queue ${formatMicros(m.queueWaitMicros)}';
          });
        },
        child: ListView(
          padding: const EdgeInsets.all(16),
          children: [
            // Guided instructions
            Card(
              margin: EdgeInsets.zero,
              child: Padding(
                padding: const EdgeInsets.all(12),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    const Text(
                      'How to test (3 steps)',
                      style: TextStyle(
                        fontWeight: FontWeight.w700,
                        fontSize: 13,
                      ),
                    ),
                    const SizedBox(height: 4),
                    Text(
                      '1. Tap Submit now → held by matches in Fields 1 & 2.\n'
                      '2. Tap Auto-Redact on Field 1 and Fill clean, then Submit → tests warn-confirm dialog on Field 4 or clean pass.\n'
                      '3. Paste a synthetic GitHub PAT into Field 5 (Exempt) → still held by mandatory credentials.',
                      style: TextStyle(
                        fontSize: 12,
                        color: scheme.onSurfaceVariant,
                      ),
                    ),
                  ],
                ),
              ),
            ),
            const SizedBox(height: 10),

            // Status + Last Metric Strip
            Card(
              margin: EdgeInsets.zero,
              color: _submitPassed == true
                  ? Colors.green.shade50
                  : _submitPassed == false
                  ? scheme.errorContainer
                  : null,
              child: Padding(
                padding: const EdgeInsets.all(12),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      _submitStatus,
                      style: const TextStyle(
                        fontWeight: FontWeight.w600,
                        fontSize: 13,
                      ),
                    ),
                    const SizedBox(height: 2),
                    Text(
                      'Last metric: $_lastMetric',
                      style: TextStyle(
                        fontFamily: 'monospace',
                        fontSize: 11,
                        color: scheme.onSurfaceVariant,
                      ),
                    ),
                  ],
                ),
              ),
            ),
            const SizedBox(height: 14),

            GuardForm(
              defaultProfile: 'support',
              expectedFields: const {
                'live_message',
                'blur_reference',
                'manual_note',
                'warn_external',
                'exempt_alias',
              },
              fields: {
                'warn_external': GuardField(
                  _externalController,
                  profile: 'warnContact',
                  trigger: GuardTrigger.onBlurAndSubmit,
                  focusNode: _externalFocus,
                ),
              },
              builder: (context, form) {
                final manualCtrl = form.controller(
                  'manual_note',
                  trigger: GuardTrigger.manual,
                );
                return Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    _FieldHeader(
                      title: '1. GuardedTextFormField',
                      badge: 'live · +labeledSecrets',
                    ),
                    GuardedTextFormField(
                      name: 'live_message',
                      initialValue: '"password": "example only"',
                      add: [GuardPacks.contextual.labeledSecrets.v1],
                      trigger: GuardTrigger.live,
                      maxLines: 2,
                      decoration: const InputDecoration(
                        border: OutlineInputBorder(),
                      ),
                    ),
                    Align(
                      alignment: Alignment.centerRight,
                      child: TextButton.icon(
                        icon: const Icon(Icons.auto_fix_high, size: 16),
                        onPressed: form.submitting
                            ? null
                            : () async {
                                final ok = await form.redactField(
                                  'live_message',
                                );
                                if (!mounted) return;
                                setState(() {
                                  _submitPassed = null;
                                  _submitStatus = ok
                                      ? 'Auto-redacted Field 1 in place.'
                                      : 'Field 1 had no complete/redact match to replace.';
                                });
                              },
                        label: const Text('Auto-Redact in place'),
                      ),
                    ),

                    const _FieldHeader(
                      title: '2. TextField.guarded()',
                      badge: 'onBlur · financial',
                    ),
                    TextField(
                      controller: _decoratedController,
                      decoration: const InputDecoration(
                        border: OutlineInputBorder(),
                      ),
                    ).guarded(
                      name: 'blur_reference',
                      profile: 'financial',
                      trigger: GuardTrigger.onBlur,
                    ),
                    const SizedBox(height: 12),

                    const _FieldHeader(
                      title: '3. form.controller()',
                      badge: 'manual trigger',
                    ),
                    TextField(
                      controller: manualCtrl,
                      decoration: InputDecoration(
                        errorText: form.errorFor('manual_note'),
                        border: const OutlineInputBorder(),
                      ),
                    ),
                    Align(
                      alignment: Alignment.centerRight,
                      child: TextButton(
                        onPressed: form.submitting
                            ? null
                            : () async {
                                final ok = await form.check('manual_note');
                                if (!mounted) return;
                                setState(() {
                                  _submitPassed = null;
                                  _submitStatus = ok
                                      ? 'Manual check on Field 3 passed.'
                                      : 'Manual check on Field 3 flagged input.';
                                });
                              },
                        child: const Text('Run form.check()'),
                      ),
                    ),

                    const _FieldHeader(
                      title: '4. External GuardField',
                      badge: 'onBlurAndSubmit · warn email',
                    ),
                    TextField(
                      controller: _externalController,
                      focusNode: _externalFocus,
                      decoration: InputDecoration(
                        errorText: form.errorFor('warn_external'),
                        border: const OutlineInputBorder(),
                      ),
                    ),
                    const SizedBox(height: 12),

                    const _FieldHeader(
                      title: '5. Exempt Field',
                      badge: 'exempt · mandatory creds',
                    ),
                    const GuardedTextFormField(
                      name: 'exempt_alias',
                      exempt: true,
                      initialValue:
                          'demo@example.invalid (allowed when exempt)',
                      decoration: InputDecoration(border: OutlineInputBorder()),
                    ),
                    const SizedBox(height: 16),

                    Row(
                      children: [
                        Expanded(
                          child: FilledButton(
                            onPressed: form.submitting
                                ? null
                                : () async {
                                    var readyFired = false;
                                    final ok = await form.submit(
                                      onWarnConfirm: (warnings) async {
                                        if (!context.mounted) return false;
                                        final proceed = await showDialog<bool>(
                                          context: context,
                                          builder: (ctx) => AlertDialog(
                                            title: const Text(
                                              'Confirm warnings?',
                                            ),
                                            content: Text(
                                              '${warnings.length} field(s) triggered a warn-only rule. Proceed anyway?',
                                            ),
                                            actions: [
                                              TextButton(
                                                onPressed: () =>
                                                    Navigator.pop(ctx, false),
                                                child: const Text('Cancel'),
                                              ),
                                              FilledButton(
                                                onPressed: () =>
                                                    Navigator.pop(ctx, true),
                                                child: const Text('Proceed'),
                                              ),
                                            ],
                                          ),
                                        );
                                        return proceed ?? false;
                                      },
                                      onReady: (values) {
                                        readyFired = true;
                                        setState(() {
                                          _submitPassed = true;
                                          _submitStatus =
                                              'PASSED: onReady received ${values.length} immutable fields (nothing transmitted).';
                                        });
                                      },
                                    );
                                    if (!ok && !readyFired && mounted) {
                                      setState(() {
                                        _submitPassed = false;
                                        _submitStatus =
                                            'HELD: GuardForm blocked submission.';
                                      });
                                    }
                                  },
                            child: Text(
                              form.submitting ? 'Checking…' : 'Submit Form',
                            ),
                          ),
                        ),
                        const SizedBox(width: 8),
                        OutlinedButton(
                          onPressed: form.submitting
                              ? null
                              : () {
                                  _decoratedController.text = 'Order 42';
                                  manualCtrl.text = 'Clean manual note';
                                  setState(() {
                                    _submitPassed = null;
                                    _submitStatus =
                                        'Cleaned Fields 2 & 3 (Field 4 still tests warn-confirm).';
                                  });
                                },
                          child: const Text('Fill clean'),
                        ),
                      ],
                    ),
                  ],
                );
              },
            ),
          ],
        ),
      ),
    );
  }
}

class _FieldHeader extends StatelessWidget {
  const _FieldHeader({required this.title, required this.badge});

  final String title;
  final String badge;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Padding(
      padding: const EdgeInsets.only(bottom: 6),
      child: Row(
        children: [
          Text(
            title,
            style: const TextStyle(fontWeight: FontWeight.w600, fontSize: 13),
          ),
          const Spacer(),
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
            decoration: BoxDecoration(
              color: scheme.secondaryContainer,
              borderRadius: BorderRadius.circular(999),
            ),
            child: Text(
              badge,
              style: TextStyle(
                fontSize: 11,
                color: scheme.onSecondaryContainer,
              ),
            ),
          ),
        ],
      ),
    );
  }
}
