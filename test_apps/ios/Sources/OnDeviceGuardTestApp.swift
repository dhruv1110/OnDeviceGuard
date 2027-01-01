import SwiftUI

@main
struct OnDeviceGuardTestApp: App {
    var body: some Scene {
        WindowGroup {
            if ProcessInfo.processInfo.arguments.contains("-guardBenchmark") {
                WorkflowBenchmarkView(autoStart: true)
            } else {
                mainTabs
            }
        }
    }

    private var mainTabs: some View {
        TabView {
            PlaygroundView()
                .tabItem { Label("Playground", systemImage: "bolt.fill") }
            SuitesView()
                .tabItem { Label("Suites", systemImage: "list.bullet.rectangle") }
        }
    }
}
