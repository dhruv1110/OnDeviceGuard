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
            id: "catalog",
            group: "Metadata & Compliance",
            title: "Catalog, Plan & Notices",
            subtitle: "Search 38 detectors + algorithms, describePlan, allowlist & notices",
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
