import 'package:flutter/material.dart';

import '../screens/suites/catalog_suite.dart';
import '../screens/suites/escalation_suite.dart';
import '../screens/suites/forms_suite.dart';
import '../screens/suites/limits_suite.dart';
import '../screens/suites/service_suite.dart';
import '../screens/suites/streaming_suite.dart';

/// A single guided test module registered in the "Suites" tab.
///
/// Adding a future SDK feature (e.g., Streaming Holdback or Local LLM Escalation)
/// only requires creating one new screen widget and appending one entry below.
final class FeatureSuite {
  const FeatureSuite({
    required this.id,
    required this.group,
    required this.title,
    required this.subtitle,
    required this.icon,
    required this.builder,
  });

  final String id;
  final String group;
  final String title;
  final String subtitle;
  final IconData icon;
  final WidgetBuilder builder;
}

final List<FeatureSuite> registeredSuites = [
  FeatureSuite(
    id: 'forms',
    group: 'Flutter Integration',
    title: 'Guarded Forms & Triggers',
    subtitle:
        'Live, onBlur, manual, auto-redact, exempt + mandatory & warn confirm',
    icon: Icons.edit_note,
    builder: (_) => const FormsSuiteScreen(),
  ),
  FeatureSuite(
    id: 'service',
    group: 'Flutter Integration',
    title: 'GuardService Callbacks',
    subtitle:
        'protect(), submitFields(), managed redact() & evaluation metrics',
    icon: Icons.shield_outlined,
    builder: (_) => const ServiceSuiteScreen(),
  ),
  FeatureSuite(
    id: 'limits',
    group: 'Core Engine & Reliability',
    title: 'v1 Low-Level, Limits & Stress',
    subtitle: 'v1 handles, cancel, fail-closed error battery & queue burst',
    icon: Icons.speed,
    builder: (_) => const LimitsSuiteScreen(),
  ),
  FeatureSuite(
    id: 'streaming',
    group: 'LLM & Moderation (0.2.0)',
    title: 'Streaming Holdback Lab',
    subtitle:
        'Live token-by-token RedactInStream vs HoldOnMatch & upstream cancel',
    icon: Icons.stream,
    builder: (_) => const StreamingSuiteScreen(),
  ),
  FeatureSuite(
    id: 'escalation',
    group: 'LLM & Moderation (0.2.0)',
    title: 'Lexicon & Local LLM Escalation',
    subtitle:
        'Obfuscated wordlists, Tier-0 short-circuit, GuardEscalator & diagnostics',
    icon: Icons.psychology_alt,
    builder: (_) => const EscalationLexiconSuiteScreen(),
  ),
  FeatureSuite(
    id: 'catalog',
    group: 'Metadata & Compliance',
    title: 'Catalog, Diff & Notices',
    subtitle: 'Search 41 detectors & algorithms, diff plans & inspect notices',
    icon: Icons.menu_book,
    builder: (_) => const CatalogSuiteScreen(),
  ),
];
