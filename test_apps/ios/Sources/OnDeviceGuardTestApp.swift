import SwiftUI

@main
struct OnDeviceGuardTestApp: App {
    var body: some Scene {
        WindowGroup {
            TabView {
                PlaygroundView()
                    .tabItem { Label("Playground", systemImage: "bolt.fill") }
                SuitesView()
                    .tabItem { Label("Suites", systemImage: "list.bullet.rectangle") }
            }
        }
    }
}
