import 'package:flutter/material.dart';
import 'package:ondevice_guard/ondevice_guard.dart';

class GuardedFormDemo extends StatefulWidget {
  const GuardedFormDemo({super.key});

  @override
  State<GuardedFormDemo> createState() => _GuardedFormDemoState();
}

class _GuardedFormDemoState extends State<GuardedFormDemo> {
  final subject = TextEditingController();
  final config = GuardConfig(
    mandatoryPacks: [GuardPacks.credentials.all.v1],
    profiles: {
      'support': GuardPlan.compose([
        GuardPacks.identity.all.v1,
        GuardPacks.financial.all.v1,
        GuardPacks.contact.all.v1,
      ]),
    },
  );

  @override
  void dispose() {
    subject.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: const Text('Guarded support request')),
    body: GuardScope(
      config: config,
      child: ListView(
        padding: const EdgeInsets.all(20),
        children: [
          const Text('Use synthetic examples only. Nothing is sent or saved.'),
          GuardForm(
            defaultProfile: 'support',
            expectedFields: const {'subject', 'message'},
            builder: (context, form) => Column(
              children: [
                TextField(
                  controller: subject,
                  decoration: const InputDecoration(labelText: 'Subject'),
                ).guarded(name: 'subject', trigger: GuardTrigger.onBlur),
                GuardedTextFormField(
                  name: 'message',
                  decoration: const InputDecoration(labelText: 'Message'),
                  initialValue: 'Remove demo@example.invalid and try again.',
                  add: [GuardPacks.contextual.labeledSecrets.v1],
                  trigger: GuardTrigger.live,
                  maxLines: 4,
                  validator: (v) =>
                      (v ?? '').trim().isEmpty ? 'Enter a message' : null,
                ),
                FilledButton(
                  onPressed: form.submitting
                      ? null
                      : () async {
                          await form.submit(
                            onReady: (checked) {
                              // In a real app only pass checked to the save/send function.
                              ScaffoldMessenger.of(context).showSnackBar(
                                const SnackBar(
                                  content: Text(
                                    'Checks complete. Nothing sent.',
                                  ),
                                ),
                              );
                            },
                          );
                        },
                  child: const Text('Check request'),
                ),
              ],
            ),
          ),
        ],
      ),
    ),
  );
}
