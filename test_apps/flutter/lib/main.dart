import 'package:flutter/material.dart';

import 'screens/playground_screen.dart';
import 'screens/suites_screen.dart';

void main() => runApp(const ManualTestApp());

class ManualTestApp extends StatelessWidget {
  const ManualTestApp({super.key});

  @override
  Widget build(BuildContext context) => MaterialApp(
    title: 'OnDeviceGuard Test',
    theme: ThemeData(colorSchemeSeed: Colors.indigo, useMaterial3: true),
    home: const _TestHome(),
  );
}

class _TestHome extends StatefulWidget {
  const _TestHome();

  @override
  State<_TestHome> createState() => _TestHomeState();
}

class _TestHomeState extends State<_TestHome> {
  int _index = 0;

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: Text(_index == 0 ? 'Playground' : 'Feature Suites')),
    body: IndexedStack(
      index: _index,
      children: const [PlaygroundScreen(), SuitesScreen()],
    ),
    bottomNavigationBar: NavigationBar(
      selectedIndex: _index,
      onDestinationSelected: (i) => setState(() => _index = i),
      destinations: const [
        NavigationDestination(
          icon: Icon(Icons.bolt_outlined),
          selectedIcon: Icon(Icons.bolt),
          label: 'Playground',
        ),
        NavigationDestination(
          icon: Icon(Icons.view_list_outlined),
          selectedIcon: Icon(Icons.view_list),
          label: 'Suites',
        ),
      ],
    ),
  );
}
