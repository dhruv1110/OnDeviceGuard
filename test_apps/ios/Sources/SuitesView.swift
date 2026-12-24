import SwiftUI

/// Register future iOS test suites here without changing app navigation.
struct FeatureSuite: Identifiable {
    let id: String
    let group: String
    let title: String
    let subtitle: String
    let icon: String
    let destination: AnyView
}

struct SuitesView: View {
    private let suites: [FeatureSuite] = [
        FeatureSuite(
            id: "limits",
            group: "Core Engine & Reliability",
            title: "v1 Low-Level, Limits & Stress",
            subtitle: "v1 handles, cancel, fail-closed error battery & queue burst",
            icon: "gauge.with.needle",
            destination: AnyView(LimitsSuiteView())
        ),
        FeatureSuite(
            id: "streaming",
            group: "LLM & Moderation (0.2.0)",
            title: "Streaming Holdback Lab",
            subtitle: "Live AsyncThrowingStream RedactInStream vs HoldOnMatch",
            icon: "waveform.path.ecg",
            destination: AnyView(StreamingSuiteView())
        ),
        FeatureSuite(
            id: "escalation",
            group: "LLM & Moderation (0.2.0)",
            title: "Lexicon & Local LLM Escalation",
            subtitle: "Obfuscated wordlists, Tier-0 short-circuit, GuardEscalator & diagnostics",
            icon: "brain.head.profile",
            destination: AnyView(EscalationLexiconSuiteView())
        ),
        FeatureSuite(
            id: "catalog",
            group: "Metadata & Compliance",
            title: "Catalog, Plan & Notices",
            subtitle: "Search 41 detectors + algorithms, describePlan, allowlist & notices",
            icon: "book.closed",
            destination: AnyView(CatalogSuiteView())
        ),
    ]

    var body: some View {
        NavigationView {
            List {
                Section {
                    Text("Guided test labs for every native Swift SDK capability. Add future features by appending one entry in SuitesView.swift.")
                        .font(.caption)
                        .foregroundColor(.secondary)
                }

                ForEach(suites) { suite in
                    Section(suite.group) {
                        NavigationLink(destination: suite.destination) {
                            HStack(spacing: 12) {
                                Image(systemName: suite.icon)
                                    .foregroundColor(.accentColor)
                                    .frame(width: 28)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(suite.title).font(.subheadline.weight(.semibold))
                                    Text(suite.subtitle).font(.caption).foregroundColor(.secondary)
                                }
                            }
                            .padding(.vertical, 4)
                        }
                    }
                }
            }
            .navigationTitle("Feature Suites")
        }
        .navigationViewStyle(.stack)
    }
}
