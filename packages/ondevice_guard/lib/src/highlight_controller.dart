part of '../ondevice_guard.dart';

/// Optional [TextEditingController] that visually highlights matched
/// [GuardPackFinding] UTF-16 ranges inside a Flutter [TextField] or
/// [GuardedTextFormField] while preserving IME composing underlines and
/// automatically clearing stale highlights on edit.
class GuardedTextEditingController extends TextEditingController {
  /// Creates a controller with optional initial text and highlight styling.
  GuardedTextEditingController({super.text, this.highlightStyle});

  /// Custom highlight style for flagged spans. Defaults to a theme-aware
  /// error underline and subtle translucent background tint.
  final TextStyle? highlightStyle;

  List<GuardPackFinding> _findings = const [];

  /// Findings currently highlighted for the unmodified text.
  List<GuardPackFinding> get findings => _findings;

  /// Replaces the highlighted findings and repaints the text field.
  void setFindings(List<GuardPackFinding> findings) {
    if (listEquals(_findings, findings)) return;
    _findings = List<GuardPackFinding>.unmodifiable(findings);
    notifyListeners();
  }

  /// Clears all visual highlights.
  void clearFindings() {
    if (_findings.isEmpty) return;
    _findings = const [];
    notifyListeners();
  }

  @override
  set value(TextEditingValue newValue) {
    if (value.text != newValue.text && _findings.isNotEmpty) {
      _findings = const [];
    }
    super.value = newValue;
  }

  @override
  TextSpan buildTextSpan({
    required BuildContext context,
    TextStyle? style,
    required bool withComposing,
  }) {
    if (_findings.isEmpty || text.isEmpty) {
      return super.buildTextSpan(
        context: context,
        style: style,
        withComposing: withComposing,
      );
    }
    final length = text.length;
    final ranges = <(int, int)>[];
    for (final f in _findings) {
      final start = f.startUtf16.clamp(0, length);
      final end = f.endUtf16.clamp(0, length);
      if (start < end) ranges.add((start, end));
    }
    if (ranges.isEmpty) {
      return super.buildTextSpan(
        context: context,
        style: style,
        withComposing: withComposing,
      );
    }
    ranges.sort((a, b) {
      final cmp = a.$1.compareTo(b.$1);
      return cmp != 0 ? cmp : a.$2.compareTo(b.$2);
    });
    final merged = <(int, int)>[];
    for (final r in ranges) {
      if (merged.isNotEmpty && r.$1 <= merged.last.$2) {
        final prev = merged.removeLast();
        merged.add((prev.$1, r.$2 > prev.$2 ? r.$2 : prev.$2));
      } else {
        merged.add(r);
      }
    }

    final composing = withComposing && value.isComposingRangeValid
        ? value.composing
        : TextRange.empty;
    final cuts = <int>{0, length};
    for (final r in merged) {
      cuts.add(r.$1);
      cuts.add(r.$2);
    }
    if (!composing.isCollapsed) {
      cuts.add(composing.start.clamp(0, length));
      cuts.add(composing.end.clamp(0, length));
    }
    final sortedCuts = cuts.toList()..sort();

    final errorColor = Theme.of(context).colorScheme.error;
    final matchStyle =
        highlightStyle ??
        TextStyle(
          decoration: TextDecoration.underline,
          decorationStyle: TextDecorationStyle.wavy,
          decorationColor: errorColor,
          backgroundColor: errorColor.withAlpha(36),
        );

    final children = <InlineSpan>[];
    for (var i = 0; i < sortedCuts.length - 1; i++) {
      final a = sortedCuts[i];
      final b = sortedCuts[i + 1];
      if (a >= b) continue;
      final isMatch = merged.any((r) => a >= r.$1 && b <= r.$2);
      final isComposing =
          !composing.isCollapsed && a >= composing.start && b <= composing.end;
      TextStyle? segmentStyle;
      if (isMatch && isComposing) {
        segmentStyle = matchStyle.copyWith(
          decoration: TextDecoration.underline,
        );
      } else if (isMatch) {
        segmentStyle = matchStyle;
      } else if (isComposing) {
        segmentStyle = const TextStyle(decoration: TextDecoration.underline);
      }
      children.add(TextSpan(text: text.substring(a, b), style: segmentStyle));
    }
    return TextSpan(style: style, children: children);
  }
}
