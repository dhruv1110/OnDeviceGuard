import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:ondevice_guard/ondevice_guard.dart';

import '../../models/catalog_lookup.dart';

class CatalogSuiteScreen extends StatefulWidget {
  const CatalogSuiteScreen({super.key});

  @override
  State<CatalogSuiteScreen> createState() => _CatalogSuiteScreenState();
}

class _CatalogSuiteScreenState extends State<CatalogSuiteScreen> {
  final _search = TextEditingController();
  GuardService? _service;
  bool _loading = true;
  List<DetectorMeta> _detectors = const [];
  int _packCount = 0;
  String? _diffSummary;
  String? _noticesPreview;

  @override
  void initState() {
    super.initState();
    unawaited(_loadInitial());
  }

  Future<GuardService?> _ensureService() async {
    if (_service != null) return _service;
    final created = await GuardService.create();
    if (!mounted) {
      await created.close();
      return null;
    }
    return _service = created;
  }

  Future<void> _loadInitial() async {
    try {
      final svc = await _ensureService();
      if (svc == null) return;
      final catalog = await svc.packCatalog();
      final detectors = indexCatalogDetectors(catalog).values.toList();
      final packs = (catalog['packs'] as List?) ?? const [];
      if (mounted) {
        setState(() {
          _detectors = detectors;
          _packCount = packs.length;
          _loading = false;
        });
      }
    } catch (_) {
      if (mounted) setState(() => _loading = false);
    }
  }

  Future<void> _runPolicyDiff() async {
    final svc = await _ensureService();
    if (svc == null) return;
    final baseline = GuardPolicies.baselineV1();
    final proposed = GuardPolicies.extendedPrivacyV1()
        .exclude(GuardDetectors.emailAddressV1)
        .configure(GuardDetectors.paymentCardV1, onMatch: GuardAction.block);
    final desc = await svc.describePolicy(proposed);
    final diff = await svc.comparePolicies(baseline, proposed);
    final doc = const JsonEncoder.withIndent(
      '  ',
    ).convert(jsonDecode(proposed.document()));
    if (mounted) {
      setState(() {
        _diffSummary =
            'Added (${diff.added.length}): ${diff.added.take(6).join(', ')}${diff.added.length > 6 ? '…' : ''}\n'
            'Removed (${diff.removed.length}): ${diff.removed.isEmpty ? 'none' : diff.removed.join(', ')}\n'
            'Changed (${diff.changed.length}): ${diff.changed.join(', ')}\n'
            'Effective rules: ${(desc['rules'] as List).length}\n\n$doc';
      });
    }
  }

  Future<void> _loadNotices() async {
    try {
      final text = await OnDeviceGuard.thirdPartyNotices();
      if (mounted) {
        setState(() {
          _noticesPreview =
              'Loaded ${text.length} chars.\n\n'
              '${text.length > 2000 ? '${text.substring(0, 2000)}\n…(truncated)' : text}';
        });
      }
    } catch (e) {
      if (mounted) {
        setState(() => _noticesPreview = 'Failed to load notices: $e');
      }
    }
  }

  @override
  void dispose() {
    _search.dispose();
    final svc = _service;
    if (svc != null) {
      unawaited(svc.close().catchError((_) {}));
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final q = _search.text.trim().toLowerCase();
    final filtered = q.isEmpty
        ? _detectors
        : _detectors
              .where(
                (d) =>
                    d.id.toLowerCase().contains(q) ||
                    d.algorithm.toLowerCase().contains(q) ||
                    d.category.toLowerCase().contains(q),
              )
              .toList();

    return Scaffold(
      appBar: AppBar(title: const Text('Catalog, Diff & Notices')),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: [
          Row(
            children: [
              Expanded(child: _StatCard('Detectors', '${_detectors.length}')),
              const SizedBox(width: 8),
              Expanded(child: _StatCard('Official Packs', '$_packCount')),
              const SizedBox(width: 8),
              Expanded(child: _StatCard('Filtered', '${filtered.length}')),
            ],
          ),
          const SizedBox(height: 12),
          Row(
            children: [
              Expanded(
                child: FilledButton.tonal(
                  onPressed: _runPolicyDiff,
                  child: const Text('Compare & Describe Plans'),
                ),
              ),
              const SizedBox(width: 8),
              OutlinedButton(
                onPressed: _loadNotices,
                child: const Text('Notices'),
              ),
            ],
          ),
          if (_diffSummary != null) ...[
            const SizedBox(height: 10),
            Card(
              margin: EdgeInsets.zero,
              child: Padding(
                padding: const EdgeInsets.all(12),
                child: SelectableText(
                  _diffSummary!,
                  style: const TextStyle(fontFamily: 'monospace', fontSize: 11),
                ),
              ),
            ),
          ],
          if (_noticesPreview != null) ...[
            const SizedBox(height: 10),
            Card(
              margin: EdgeInsets.zero,
              child: Padding(
                padding: const EdgeInsets.all(12),
                child: SelectableText(
                  _noticesPreview!,
                  style: const TextStyle(fontFamily: 'monospace', fontSize: 11),
                ),
              ),
            ),
          ],
          const SizedBox(height: 14),
          TextField(
            controller: _search,
            onChanged: (_) => setState(() {}),
            decoration: const InputDecoration(
              labelText: 'Filter detectors by ID, category, or algorithm',
              prefixIcon: Icon(Icons.search),
              border: OutlineInputBorder(),
              isDense: true,
            ),
          ),
          const SizedBox(height: 10),
          if (_loading)
            const Center(
              child: Padding(
                padding: EdgeInsets.all(24),
                child: CircularProgressIndicator(),
              ),
            )
          else
            for (final d in filtered)
              Padding(
                padding: const EdgeInsets.only(bottom: 8),
                child: Card(
                  margin: EdgeInsets.zero,
                  child: Padding(
                    padding: const EdgeInsets.all(10),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Row(
                          children: [
                            Expanded(
                              child: Text(
                                d.id,
                                style: const TextStyle(
                                  fontFamily: 'monospace',
                                  fontSize: 12,
                                  fontWeight: FontWeight.w700,
                                ),
                              ),
                            ),
                            Container(
                              padding: const EdgeInsets.symmetric(
                                horizontal: 8,
                                vertical: 2,
                              ),
                              decoration: BoxDecoration(
                                color: scheme.primaryContainer,
                                borderRadius: BorderRadius.circular(999),
                              ),
                              child: Text(
                                friendlyCategory(d.category),
                                style: TextStyle(
                                  fontSize: 11,
                                  color: scheme.onPrimaryContainer,
                                ),
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: 4),
                        Text(
                          'Method: ${d.algorithm}',
                          style: const TextStyle(fontSize: 12),
                        ),
                        Text(
                          'Evidence: ${d.evidence} · View: ${d.view} · Coverage: ${d.coverage}',
                          style: TextStyle(
                            fontSize: 11,
                            color: scheme.onSurfaceVariant,
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
        ],
      ),
    );
  }
}

class _StatCard extends StatelessWidget {
  const _StatCard(this.label, this.value);

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Card(
      margin: EdgeInsets.zero,
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 10, horizontal: 8),
        child: Column(
          children: [
            Text(
              value,
              style: const TextStyle(fontSize: 16, fontWeight: FontWeight.w700),
            ),
            Text(
              label,
              style: TextStyle(fontSize: 11, color: scheme.onSurfaceVariant),
            ),
          ],
        ),
      ),
    );
  }
}
