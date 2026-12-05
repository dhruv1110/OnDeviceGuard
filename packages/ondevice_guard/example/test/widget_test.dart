import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ondevice_guard_example/main.dart';

void main() {
  testWidgets('Shows supported coverage and explicit check action', (
    tester,
  ) async {
    await tester.pumpWidget(const MyApp());
    expect(find.text('Check text'), findsOneWidget);
    expect(find.byType(TextField), findsOneWidget);
  });
}
