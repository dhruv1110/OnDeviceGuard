import OnDeviceGuard
import SwiftUI

struct CatalogSuiteView: View {
    @State private var searchText = ""
    @State private var allowlistSample = "de\u{200B}89 3704"
    @State private var detectors: [PackDetectorDescriptor] = []
    @State private var packCount = 0
    @State private var extraOutput = ""

    private var filteredDetectors: [PackDetectorDescriptor] {
        let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return detectors }
        return detectors.filter {
            $0.id.lowercased().contains(q)
                || $0.algorithm.lowercased().contains(q)
                || $0.category.lowercased().contains(q)
        }
    }

    var body: some View {
        List {
            Section("Overview") {
                HStack {
                    stat("Detectors", "\(detectors.count)")
                    Spacer()
                    stat("Packs", "\(packCount)")
                    Spacer()
                    stat("Filtered", "\(filteredDetectors.count)")
                }
                HStack {
                    Button("Describe Plan") { describeSamplePlan() }
                        .buttonStyle(.bordered)
                    Button("Notices") { loadNotices() }
                        .buttonStyle(.bordered)
                }
            }

            Section("Allowlist Normalizer") {
                HStack {
                    TextField("Term", text: $allowlistSample)
                    Button("Normalize") { normalizeSample() }
                        .buttonStyle(.bordered)
                }
            }

            if !extraOutput.isEmpty {
                Section("Output") {
                    Text(extraOutput)
                        .font(.system(.caption2, design: .monospaced))
                        .textSelection(.enabled)
                }
            }

            Section("Embedded Detectors & Algorithms (\(filteredDetectors.count))") {
                ForEach(filteredDetectors, id: \.id) { d in
                    VStack(alignment: .leading, spacing: 3) {
                        HStack {
                            Text(d.id).font(.system(.caption, design: .monospaced).weight(.bold))
                            Spacer()
                            Text(friendlyCategory(d.category))
                                .font(.caption2)
                                .foregroundColor(.accentColor)
                        }
                        Text("Method: \(d.algorithm)").font(.caption)
                        Text("Evidence: \(d.evidence) · View: \(d.view) · Coverage: \(d.coverage)")
                            .font(.caption2)
                            .foregroundColor(.secondary)
                    }
                    .padding(.vertical, 2)
                }
            }
        }
        .searchable(text: $searchText, prompt: "Filter detectors or algorithms")
        .navigationTitle("Catalog & Notices")
        .task { await loadCatalog() }
    }

    private func stat(_ label: String, _ value: String) -> some View {
        VStack {
            Text(value).font(.headline)
            Text(label).font(.caption2).foregroundColor(.secondary)
        }
    }

    private func loadCatalog() async {
        do {
            let engine = try GuardEngine(limits: nil)
            let cat = try engine.packCatalogModel()
            await engine.shutdown()
            detectors = cat.detectors
            packCount = cat.packs.count
        } catch {
            extraOutput = "Catalog error: \(error)"
        }
    }

    private func describeSamplePlan() {
        Task {
            do {
                let engine = try GuardEngine(limits: nil)
                let doc = try PackPolicyBuilder(id: "ios.sample", version: "1")
                    .addingMandatory(GuardPacks.credentialsAllV1)
                    .including(GuardPacks.privacyExtendedV1)
                    .excluding(GuardDetectors.emailAddressV1)
                    .overriding(GuardDetectors.paymentCardV1, onMatch: .block)
                    .buildJson()
                let compiled = try engine.compilePlan(document: doc)
                extraOutput = "describePlan():\n\(compiled.describePlan())"
                await engine.shutdown()
            } catch {
                extraOutput = "Describe error: \(error)"
            }
        }
    }

    private func normalizeSample() {
        do {
            extraOutput = "Normalized term: \(try normalizeAllowlistTerm(term: allowlistSample))"
        } catch {
            extraOutput = "Normalize error: \(error)"
        }
    }

    private func loadNotices() {
        do {
            let text = try thirdPartyNotices()
            let preview = text.count > 2000 ? String(text.prefix(2000)) + "\n…(truncated)" : text
            extraOutput = "ThirdPartyNotices (\(text.count) chars):\n\n\(preview)"
        } catch {
            extraOutput = "Notices error: \(error)"
        }
    }
}
