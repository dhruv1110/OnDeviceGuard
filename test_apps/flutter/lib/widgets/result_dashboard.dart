import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:ondevice_guard/ondevice_guard.dart';

import '../models/catalog_lookup.dart';

/// Decluttered, structured scan summary showing verdict, exact timing metrics,
/// redacted output, per-match detection method/algorithm cards, and expandable coverage.
class ResultDashboard extends StatelessWidget {
  const ResultDashboard({
    super.key,
    required this.report,
    required this.apiUsed,
    required this.detectorCatalog,
    this.redactedText,
    this.submitNote,
    this.customPattern,
    this.onRetry,
    this.onRedact,
  });

  final GuardReport report;
  final String apiUsed;
  final Map<String, DetectorMeta> detectorCatalog;
  final String? redactedText;
  final String? submitNote;
  final String? customPattern;
  final VoidCallback? onRetry;
  final VoidCallback? onRedact;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final (verdictLabel, verdictBg, verdictFg) = _verdictStyle(scheme);
    final completedRules = report.coverage
        .where((c) => c.state == GuardCoverageState.completed)
        .length;

    return Card(
      margin: EdgeInsets.zero,
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            // 1. Verdict & API used
            Row(
              children: [
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 10,
                    vertical: 4,
                  ),
                  decoration: BoxDecoration(
                    color: verdictBg,
                    borderRadius: BorderRadius.circular(999),
                  ),
                  child: Text(
                    verdictLabel,
                    style: TextStyle(
                      color: verdictFg,
                      fontWeight: FontWeight.w700,
                      fontSize: 12,
                    ),
                  ),
                ),
                const Spacer(),
                Text(
                  'status: ${report.status.name}',
                  style: TextStyle(
                    fontSize: 12,
                    color: scheme.onSurfaceVariant,
                    fontFamily: 'monospace',
                  ),
                ),
              ],
            ),
            const SizedBox(height: 6),
            Text(
              'API: $apiUsed${submitNote != null ? ' · $submitNote' : ''}',
              style: TextStyle(fontSize: 12, color: scheme.onSurfaceVariant),
            ),
            const SizedBox(height: 12),

            // 2. 3-Column Metrics Strip
            Row(
              children: [
                Expanded(
                  child: _MetricTile(
                    label: 'Scan Time',
                    value: formatMicros(report.elapsedMicros),
                    sub: '${report.elapsedMicros} µs',
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: _MetricTile(
                    label: 'Queue Wait',
                    value: formatMicros(report.queueWaitMicros),
                    sub: '${report.queueWaitMicros} µs',
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: _MetricTile(
                    label: 'Rules / Hits',
                    value: '$completedRules/${report.coverage.length}',
                    sub:
                        '${report.findings.length} match${report.findings.length == 1 ? '' : 'es'}',
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),

            // 3. GuardReview action bar (only when non-submittable)
            if (!report.canSubmit) ...[
              Container(
                padding: const EdgeInsets.all(10),
                decoration: BoxDecoration(
                  color: scheme.surfaceContainerHighest.withAlpha(120),
                  borderRadius: BorderRadius.circular(10),
                ),
                child: GuardReview(
                  report: report,
                  onRetry: onRetry,
                  onRedact: onRedact,
                ),
              ),
              const SizedBox(height: 12),
            ],

            // 4. Redacted Output Box (when applicable)
            if (redactedText != null) ...[
              Container(
                padding: const EdgeInsets.all(10),
                decoration: BoxDecoration(
                  color: scheme.surfaceContainerLow,
                  borderRadius: BorderRadius.circular(10),
                  border: Border.all(color: scheme.outlineVariant),
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Text(
                          'Redacted Output',
                          style: TextStyle(
                            fontSize: 12,
                            fontWeight: FontWeight.w600,
                            color: scheme.onSurfaceVariant,
                          ),
                        ),
                        const Spacer(),
                        IconButton(
                          visualDensity: VisualDensity.compact,
                          tooltip: 'Copy redacted text',
                          icon: const Icon(Icons.copy, size: 16),
                          onPressed: () {
                            Clipboard.setData(
                              ClipboardData(text: redactedText!),
                            );
                            ScaffoldMessenger.of(context).showSnackBar(
                              const SnackBar(
                                content: Text('Redacted text copied.'),
                                duration: Duration(seconds: 1),
                              ),
                            );
                          },
                        ),
                      ],
                    ),
                    SelectableText(redactedText!),
                  ],
                ),
              ),
              const SizedBox(height: 12),
            ],

            // 5. Per-Match Detection Method Cards
            Text(
              'Detected Matches & Methods (${report.findings.length})',
              style: TextStyle(
                fontSize: 12,
                fontWeight: FontWeight.w700,
                color: scheme.onSurfaceVariant,
              ),
            ),
            const SizedBox(height: 6),
            if (report.findings.isEmpty)
              Container(
                padding: const EdgeInsets.all(10),
                decoration: BoxDecoration(
                  color: scheme.surfaceContainerLow,
                  borderRadius: BorderRadius.circular(10),
                ),
                child: const Text(
                  'No sensitive patterns matched across all active rules.',
                  style: TextStyle(fontSize: 12),
                ),
              )
            else
              for (final f in report.findings)
                Padding(
                  padding: const EdgeInsets.only(bottom: 8),
                  child: _FindingMethodCard(
                    finding: f,
                    meta: detectorCatalog[f.detector],
                    customPattern: customPattern,
                  ),
                ),

            // 6. Collapsible Rule Coverage & Technical IDs
            ExpansionTile(
              tilePadding: EdgeInsets.zero,
              childrenPadding: const EdgeInsets.only(bottom: 6),
              title: Text(
                'Rule coverage & technical IDs ($completedRules/${report.coverage.length} ok)',
                style: TextStyle(
                  fontSize: 12,
                  fontWeight: FontWeight.w600,
                  color: scheme.primary,
                ),
              ),
              children: [
                Align(
                  alignment: Alignment.centerLeft,
                  child: Text(
                    'policy: ${report.policyId}@${report.policyVersion}\n'
                    'packs: ${report.packs.join(', ')}\n'
                    'warnings: ${report.warnings.isEmpty ? 'none' : report.warnings.join(', ')}\n'
                    'evalId: ${report.evaluationId} · snapId: ${report.snapshotId}',
                    style: TextStyle(
                      fontFamily: 'monospace',
                      fontSize: 11,
                      color: scheme.onSurfaceVariant,
                    ),
                  ),
                ),
                const SizedBox(height: 6),
                for (final c in report.coverage)
                  Padding(
                    padding: const EdgeInsets.symmetric(vertical: 2),
                    child: Row(
                      children: [
                        Expanded(
                          child: Text(
                            c.ruleId,
                            style: const TextStyle(
                              fontFamily: 'monospace',
                              fontSize: 11,
                            ),
                            overflow: TextOverflow.ellipsis,
                          ),
                        ),
                        Text(
                          '${c.state.name} · ${c.processedUtf8Bytes}B',
                          style: TextStyle(
                            fontFamily: 'monospace',
                            fontSize: 11,
                            color: c.state == GuardCoverageState.completed
                                ? Colors.green.shade700
                                : scheme.error,
                          ),
                        ),
                      ],
                    ),
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  (String, Color, Color) _verdictStyle(ColorScheme scheme) {
    if (report.canSubmit) {
      return (
        'ALLOWED · Safe to Submit',
        Colors.green.shade100,
        Colors.green.shade900,
      );
    }
    return switch (report.action) {
      GuardAction.redact => (
        'REDACTED · Submit Held',
        Colors.amber.shade100,
        Colors.amber.shade900,
      ),
      GuardAction.warn => (
        'WARN · Confirm Required',
        Colors.orange.shade100,
        Colors.orange.shade900,
      ),
      GuardAction.block => (
        'BLOCKED · Submit Held',
        scheme.errorContainer,
        scheme.onErrorContainer,
      ),
      GuardAction.needsReview => (
        'NEEDS REVIEW · Held',
        scheme.errorContainer,
        scheme.onErrorContainer,
      ),
      GuardAction.allow => (
        'INCOMPLETE · Held',
        scheme.errorContainer,
        scheme.onErrorContainer,
      ),
    };
  }
}

class _MetricTile extends StatelessWidget {
  const _MetricTile({
    required this.label,
    required this.value,
    required this.sub,
  });

  final String label;
  final String value;
  final String sub;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 8),
      decoration: BoxDecoration(
        color: scheme.surfaceContainerLow,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: scheme.outlineVariant),
      ),
      child: Column(
        children: [
          Text(
            label,
            style: TextStyle(fontSize: 11, color: scheme.onSurfaceVariant),
          ),
          const SizedBox(height: 2),
          Text(
            value,
            style: const TextStyle(
              fontSize: 13,
              fontWeight: FontWeight.w700,
              fontFamily: 'monospace',
            ),
          ),
          Text(
            sub,
            style: TextStyle(fontSize: 10, color: scheme.onSurfaceVariant),
          ),
        ],
      ),
    );
  }
}

class _FindingMethodCard extends StatelessWidget {
  const _FindingMethodCard({
    required this.finding,
    required this.meta,
    this.customPattern,
  });

  final GuardPackFinding finding;
  final DetectorMeta? meta;
  final String? customPattern;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final method =
        finding.detector == GuardDetectors.customRegexV1 &&
            customPattern != null &&
            customPattern!.isNotEmpty
        ? 'Bounded Rust regex ($customPattern)'
        : (meta?.algorithm.isNotEmpty == true
              ? meta!.algorithm
              : finding.detector);
    final view = meta?.view.isNotEmpty == true ? meta!.view : 'original';

    return Container(
      padding: const EdgeInsets.all(10),
      decoration: BoxDecoration(
        color: scheme.surfaceContainerLow,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: scheme.outlineVariant),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  finding.detector,
                  style: const TextStyle(
                    fontFamily: 'monospace',
                    fontSize: 12,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
                decoration: BoxDecoration(
                  color: scheme.primaryContainer,
                  borderRadius: BorderRadius.circular(999),
                ),
                child: Text(
                  friendlyCategory(finding.category),
                  style: TextStyle(
                    fontSize: 11,
                    fontWeight: FontWeight.w600,
                    color: scheme.onPrimaryContainer,
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 4),
          Text('Method: $method', style: const TextStyle(fontSize: 12)),
          const SizedBox(height: 2),
          Wrap(
            spacing: 12,
            runSpacing: 2,
            children: [
              Text(
                'Evidence: ${finding.evidence}',
                style: TextStyle(fontSize: 11, color: scheme.onSurfaceVariant),
              ),
              Text(
                'View: $view',
                style: TextStyle(fontSize: 11, color: scheme.onSurfaceVariant),
              ),
              Text(
                'Rule: ${finding.ruleId}',
                style: TextStyle(fontSize: 11, color: scheme.onSurfaceVariant),
              ),
            ],
          ),
          const Divider(height: 12),
          Text(
            'Span  UTF-16: ${finding.startUtf16}..${finding.endUtf16}  ·  UTF-8: ${finding.startUtf8}..${finding.endUtf8}',
            style: TextStyle(
              fontFamily: 'monospace',
              fontSize: 11,
              color: scheme.onSurfaceVariant,
            ),
          ),
        ],
      ),
    );
  }
}
