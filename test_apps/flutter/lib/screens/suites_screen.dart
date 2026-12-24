import 'package:flutter/material.dart';

import '../models/feature_registry.dart';

class SuitesScreen extends StatelessWidget {
  const SuitesScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final groups = <String, List<FeatureSuite>>{};
    for (final suite in registeredSuites) {
      groups.putIfAbsent(suite.group, () => []).add(suite);
    }

    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        Text(
          'Guided test labs for each SDK capability. Add future features by registering one entry in lib/models/feature_registry.dart.',
          style: TextStyle(fontSize: 13, color: scheme.onSurfaceVariant),
        ),
        const SizedBox(height: 14),
        for (final entry in groups.entries) ...[
          Padding(
            padding: const EdgeInsets.only(bottom: 8, top: 4),
            child: Text(
              entry.key.toUpperCase(),
              style: TextStyle(
                fontSize: 11,
                fontWeight: FontWeight.w700,
                letterSpacing: 0.6,
                color: scheme.onSurfaceVariant,
              ),
            ),
          ),
          for (final suite in entry.value)
            Padding(
              padding: const EdgeInsets.only(bottom: 10),
              child: Card(
                margin: EdgeInsets.zero,
                child: ListTile(
                  leading: CircleAvatar(
                    backgroundColor: scheme.primaryContainer,
                    foregroundColor: scheme.onPrimaryContainer,
                    child: Icon(suite.icon, size: 20),
                  ),
                  title: Text(
                    suite.title,
                    style: const TextStyle(fontWeight: FontWeight.w600),
                  ),
                  subtitle: Text(
                    suite.subtitle,
                    style: const TextStyle(fontSize: 12),
                  ),
                  trailing: const Icon(Icons.chevron_right),
                  onTap: () => Navigator.of(
                    context,
                  ).push(MaterialPageRoute<void>(builder: suite.builder)),
                ),
              ),
            ),
        ],
      ],
    );
  }
}
