import 'package:flutter_test/flutter_test.dart';
import 'package:ondevice_guard_test_app/main.dart';

void main() {
  testWidgets(
    'manual test app renders 2-tab Playground and Suites navigation',
    (tester) async {
      await tester.pumpWidget(const ManualTestApp());

      // Playground is visible on launch
      expect(find.text('Playground'), findsAtLeastNWidgets(1));
      expect(find.text('Active Policy'), findsOneWidget);
      expect(find.text('Policy'), findsOneWidget);
      expect(find.text('Redact'), findsOneWidget);

      // Policy bottom sheet opens cleanly
      await tester.tap(find.text('Policy'));
      await tester.pumpAndSettle();
      expect(find.text('Policy Configuration'), findsOneWidget);
      await tester.tap(find.text('Done'));
      await tester.pumpAndSettle();

      // Switching to Suites shows all registered guided labs
      await tester.tap(find.text('Suites'));
      await tester.pumpAndSettle();
      expect(find.text('Guarded Forms & Triggers'), findsOneWidget);
      expect(find.text('GuardService Callbacks'), findsOneWidget);
      expect(find.text('v1 Low-Level, Limits & Stress'), findsOneWidget);
      expect(find.text('Catalog, Diff & Notices'), findsOneWidget);
    },
  );
}
