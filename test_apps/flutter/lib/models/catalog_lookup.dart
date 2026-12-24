/// Detector metadata extracted from the compiled binary's `packCatalog()`.
final class DetectorMeta {
  const DetectorMeta({
    required this.id,
    required this.category,
    required this.label,
    required this.view,
    required this.coverage,
    required this.evidence,
    required this.algorithm,
  });

  factory DetectorMeta.fromJson(Map<String, dynamic> row) => DetectorMeta(
    id: (row['id'] as String?) ?? '',
    category: (row['category'] as String?) ?? '',
    label: (row['label'] as String?) ?? '',
    view: (row['view'] as String?) ?? '',
    coverage: (row['coverage'] as String?) ?? '',
    evidence: (row['evidence'] as String?) ?? '',
    algorithm: (row['algorithm'] as String?) ?? '',
  );

  final String id;
  final String category;
  final String label;
  final String view;
  final String coverage;
  final String evidence;
  final String algorithm;
}

/// Maps `packCatalog()` JSON into quick detector lookups by ID.
Map<String, DetectorMeta> indexCatalogDetectors(Map<String, dynamic> catalog) {
  final raw = (catalog['detectors'] as List?) ?? const [];
  final map = <String, DetectorMeta>{};
  for (final item in raw) {
    if (item is Map<String, dynamic>) {
      final meta = DetectorMeta.fromJson(item);
      if (meta.id.isNotEmpty) map[meta.id] = meta;
    }
  }
  return map;
}

String formatMicros(int micros) {
  final ms = micros / 1000.0;
  return '${ms.toStringAsFixed(2)} ms';
}

String friendlyCategory(String raw) => switch (raw) {
  'piiFinancial' => 'Financial PII',
  'piiIdentity' => 'Government ID',
  'piiContact' => 'Contact PII',
  'secretCredential' => 'Secret Credential',
  'credentialIdentifier' => 'Credential ID',
  'custom' => 'Custom Rule',
  _ => raw,
};
