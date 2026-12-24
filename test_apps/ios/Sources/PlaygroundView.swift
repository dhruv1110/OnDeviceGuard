import OnDeviceGuard
import SwiftUI

struct PlaygroundView: View {
    @State private var selectedSampleIndex = 0
    @State private var inputText = SyntheticSamples.all[0].text
    @State private var showPolicySheet = false

    @State private var useExtended = true
    @State private var includeLabeledSecrets = true
    @State private var mandatoryCredentials = true
    @State private var excludeEmail = false
    @State private var overrideCard = false
    @State private var enableCustomRegex = true
    @State private var customPattern = #"\bDEMO-[0-9]{4}\b"#
    @State private var allowlistTerm = ""
    @State private var selectedActionIndex = 4 // block

    @State private var catalogMap: [String: PackDetectorDescriptor] = [:]
    @State private var busy = false
    @State private var report: PackReport?
    @State private var redactedText: String?
    @State private var apiUsed = ""
    @State private var submitNote: String?
    @State private var errorMessage: String?
    @State private var showCoverage = false

    private let actions: [(String, Action)] = [
        ("allow", .allow),
        ("warn", .warn),
        ("redact", .redact),
        ("needsReview", .needsReview),
        ("block", .block),
    ]

    private var activePolicySummary: String {
        var parts = [useExtended ? "Extended Privacy v1" : "Baseline v1"]
        if includeLabeledSecrets { parts.append("Labeled Secrets") }
        if mandatoryCredentials { parts.append("Mandatory Creds") }
        if enableCustomRegex { parts.append("Custom Regex") }
        if excludeEmail { parts.append("No Email") }
        if overrideCard { parts.append("Card→\(actions[selectedActionIndex].0)") }
        return parts.joined(separator: " · ")
    }

    var body: some View {
        NavigationView {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    // 1. Active Policy Pill + Sheet Trigger
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Active Policy")
                                .font(.caption2)
                                .foregroundColor(.secondary)
                            Text(activePolicySummary)
                                .font(.caption.weight(.semibold))
                                .lineLimit(2)
                        }
                        Spacer()
                        Button {
                            showPolicySheet = true
                        } label: {
                            Label("Policy", systemImage: "slider.horizontal.3")
                                .font(.caption.weight(.semibold))
                        }
                        .buttonStyle(.bordered)
                    }
                    .padding(12)
                    .background(Color(.secondarySystemBackground))
                    .cornerRadius(12)

                    // 2. Guided Samples + Hint
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(Array(SyntheticSamples.all.enumerated()), id: \.offset) { idx, sample in
                                Button(sample.label) {
                                    selectedSampleIndex = idx
                                    inputText = sample.text
                                    report = nil
                                    redactedText = nil
                                    errorMessage = nil
                                }
                                .buttonStyle(.bordered)
                                .tint(idx == selectedSampleIndex ? .accentColor : .secondary)
                                .controlSize(.small)
                            }
                        }
                    }
                    Text(SyntheticSamples.all[selectedSampleIndex].hint)
                        .font(.caption)
                        .foregroundColor(.secondary)

                    // 3. Input + Clean Action Row
                    TextEditor(text: $inputText)
                        .frame(minHeight: 84)
                        .padding(6)
                        .overlay(
                            RoundedRectangle(cornerRadius: 10)
                                .stroke(Color(.separator), lineWidth: 1)
                        )

                    HStack(spacing: 8) {
                        Button(busy ? "Scanning…" : "Redact") { Task { await run(mode: "redact") } }
                            .buttonStyle(.borderedProminent)
                            .frame(maxWidth: .infinity)
                        Button("Evaluate") { Task { await run(mode: "evaluate") } }
                            .buttonStyle(.bordered)
                            .frame(maxWidth: .infinity)
                        Button("Submit") { Task { await run(mode: "submit") } }
                            .buttonStyle(.bordered)
                            .frame(maxWidth: .infinity)
                    }
                    .disabled(busy)

                    // 4. Error Banner or Decluttered Result Dashboard
                    if let errorMessage {
                        Text(errorMessage)
                            .font(.caption.weight(.semibold))
                            .foregroundColor(.red)
                            .padding(12)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(Color.red.opacity(0.12))
                            .cornerRadius(12)
                    } else if let report {
                        resultDashboard(report)
                    } else {
                        Text("Tap Redact, Evaluate, or Submit to inspect scan time, queue wait, detection methods, UTF-16/UTF-8 spans, and rule coverage.")
                            .font(.caption)
                            .foregroundColor(.secondary)
                            .padding(12)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(Color(.secondarySystemBackground))
                            .cornerRadius(12)
                    }
                }
                .padding(16)
            }
            .navigationTitle("Playground")
            .sheet(isPresented: $showPolicySheet) {
                policySheet
            }
        }
        .navigationViewStyle(.stack)
    }

    @ViewBuilder
    private func resultDashboard(_ r: PackReport) -> some View {
        let completed = r.coverage.filter { $0.state == "completed" }.count
        VStack(alignment: .leading, spacing: 12) {
            // Verdict + API
            HStack {
                Text(verdictLabel(r))
                    .font(.caption.weight(.bold))
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                    .background(verdictColor(r).opacity(0.16))
                    .foregroundColor(verdictColor(r))
                    .cornerRadius(999)
                Spacer()
                Text("status: \(r.status)")
                    .font(.system(.caption2, design: .monospaced))
                    .foregroundColor(.secondary)
            }
            Text("API: \(apiUsed)\(submitNote.map { " · \($0)" } ?? "")")
                .font(.caption2)
                .foregroundColor(.secondary)

            // 3-Column Metrics Strip
            HStack(spacing: 8) {
                metricTile(title: "Scan Time", value: formatMicros(r.elapsedMicros), sub: "\(r.elapsedMicros) µs")
                metricTile(title: "Queue Wait", value: formatMicros(r.queueWaitMicros), sub: "\(r.queueWaitMicros) µs")
                metricTile(title: "Rules / Hits", value: "\(completed)/\(r.coverage.count)", sub: "\(r.findings.count) hit(s)")
            }

            // Redacted Output
            if let redactedText {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Redacted Output")
                        .font(.caption2.weight(.semibold))
                        .foregroundColor(.secondary)
                    Text(redactedText)
                        .font(.caption)
                        .textSelection(.enabled)
                }
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color(.systemBackground))
                .cornerRadius(10)
            }

            // Per-Match Detection Method Cards
            Text("Detected Matches & Methods (\(r.findings.count))")
                .font(.caption.weight(.bold))
                .foregroundColor(.secondary)

            if r.findings.isEmpty {
                Text("No sensitive patterns matched across all active rules.")
                    .font(.caption)
                    .foregroundColor(.secondary)
            } else {
                ForEach(Array(r.findings.enumerated()), id: \.offset) { _, f in
                    findingCard(f)
                }
            }

            // Expandable Coverage & IDs
            DisclosureGroup("Rule coverage & technical IDs (\(completed)/\(r.coverage.count) ok)", isExpanded: $showCoverage) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("policy: \(r.policyId)@\(r.policyVersion)\npacks: \(r.packs.joined(separator: ", "))\nevalId: \(r.evaluationId) · snapId: \(r.snapshotId)")
                        .font(.system(.caption2, design: .monospaced))
                        .foregroundColor(.secondary)
                    ForEach(Array(r.coverage.enumerated()), id: \.offset) { _, c in
                        HStack {
                            Text(c.ruleId)
                                .font(.system(.caption2, design: .monospaced))
                                .lineLimit(1)
                            Spacer()
                            Text("\(c.state) · \(c.processedUtf8Bytes)B")
                                .font(.system(.caption2, design: .monospaced))
                                .foregroundColor(c.state == "completed" ? .green : .red)
                        }
                    }
                }
                .padding(.top, 6)
            }
            .font(.caption.weight(.semibold))
        }
        .padding(14)
        .background(Color(.secondarySystemBackground))
        .cornerRadius(14)
    }

    private func metricTile(title: String, value: String, sub: String) -> some View {
        VStack(spacing: 2) {
            Text(title).font(.caption2).foregroundColor(.secondary)
            Text(value).font(.system(.caption, design: .monospaced).weight(.bold))
            Text(sub).font(.caption2).foregroundColor(.secondary)
        }
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity)
        .background(Color(.systemBackground))
        .cornerRadius(10)
    }

    private func findingCard(_ f: PackFinding) -> some View {
        let meta = catalogMap[f.detector]
        let method = (f.detector == GuardDetectors.customRegexV1 && !customPattern.isEmpty)
            ? "Bounded Rust regex (\(customPattern))"
            : (meta?.algorithm ?? f.detector)
        let viewName = meta?.view ?? "original"

        return VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(f.detector)
                    .font(.system(.caption, design: .monospaced).weight(.bold))
                Spacer()
                Text(friendlyCategory(f.category))
                    .font(.caption2.weight(.semibold))
                    .padding(.horizontal, 8)
                    .padding(.vertical, 2)
                    .background(Color.accentColor.opacity(0.15))
                    .cornerRadius(999)
            }
            Text("Method: \(method)").font(.caption)
            Text("Evidence: \(f.evidence) · View: \(viewName) · Rule: \(f.ruleId)")
                .font(.caption2)
                .foregroundColor(.secondary)
            Text("Span  UTF-16: \(f.startUtf16)..\(f.endUtf16) · UTF-8: \(f.startUtf8)..\(f.endUtf8)")
                .font(.system(.caption2, design: .monospaced))
                .foregroundColor(.secondary)
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(.systemBackground))
        .cornerRadius(10)
    }

    private var policySheet: some View {
        NavigationView {
            Form {
                Section("Base Pack Preset") {
                    Picker("Preset", selection: $useExtended) {
                        Text("Extended Privacy (38)").tag(true)
                        Text("Baseline v1 (5)").tag(false)
                    }
                    .pickerStyle(.segmented)
                }
                Section("Add-ons & Overrides") {
                    Toggle("contextual.labeledSecrets@v1", isOn: $includeLabeledSecrets)
                    Toggle("Mandatory credentials.all@v1", isOn: $mandatoryCredentials)
                    Toggle("Exclude emailAddress@v1", isOn: $excludeEmail)
                    Toggle("Override paymentCard@v1 action", isOn: $overrideCard)
                    Toggle("Enable custom regex app pack", isOn: $enableCustomRegex)
                    Picker("Custom / Override Action", selection: $selectedActionIndex) {
                        ForEach(0..<actions.count, id: \.self) { idx in
                            Text(actions[idx].0).tag(idx)
                        }
                    }
                    if enableCustomRegex {
                        TextField("Custom Rust regex", text: $customPattern)
                            .autocorrectionDisabled()
                            .textInputAutocapitalization(.never)
                        TextField("Optional allowlist term (e.g. DEMO-1234)", text: $allowlistTerm)
                            .autocorrectionDisabled()
                            .textInputAutocapitalization(.never)
                    }
                }
            }
            .navigationTitle("Policy Configuration")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { showPolicySheet = false }
                }
            }
        }
    }

    private func verdictLabel(_ r: PackReport) -> String {
        if r.canSubmit { return "ALLOWED · Safe to Submit" }
        switch r.action {
        case "redact": return "REDACTED · Submit Held"
        case "warn": return "WARN · Confirm Required"
        case "block": return "BLOCKED · Submit Held"
        case "needsReview": return "NEEDS REVIEW · Held"
        default: return "INCOMPLETE · Held"
        }
    }

    private func verdictColor(_ r: PackReport) -> Color {
        if r.canSubmit { return .green }
        return r.action == "redact" || r.action == "warn" ? .orange : .red
    }

    private func buildPolicy() -> PackPolicyBuilder {
        let action = actions[selectedActionIndex].1
        var builder = PackPolicyBuilder(id: "ios.playground", version: "1")
            .including(useExtended ? GuardPacks.privacyExtendedV1 : GuardPacks.baselineSupportedPiiAndSecretsV1)
        if includeLabeledSecrets { builder = builder.including(GuardPacks.contextualLabeledSecretsV1) }
        if mandatoryCredentials { builder = builder.addingMandatory(GuardPacks.credentialsAllV1) }
        if excludeEmail { builder = builder.excluding(GuardDetectors.emailAddressV1) }
        if overrideCard { builder = builder.overriding(GuardDetectors.paymentCardV1, onMatch: action) }
        let pattern = customPattern.trimmingCharacters(in: .whitespacesAndNewlines)
        if enableCustomRegex && !pattern.isEmpty {
            let trimmedAllow = allowlistTerm.trimmingCharacters(in: .whitespacesAndNewlines)
            let customPack = PackDefinitionSpec(
                id: "com.example.iosplayground",
                version: 1,
                rules: [
                    PackRuleSpec.customRegex(
                        id: "custom_ticket",
                        pattern: pattern,
                        onMatch: action,
                        allowlist: trimmedAllow.isEmpty ? [] : [trimmedAllow]
                    )
                ]
            )
            builder = builder.defining(customPack, include: true)
        }
        return builder
    }

    private func run(mode: String) async {
        busy = true
        errorMessage = nil
        submitNote = nil
        defer { busy = false }

        do {
            let engine = try GuardEngine(limits: nil)
            do {
                if catalogMap.isEmpty, let cat = try? engine.packCatalogModel() {
                    catalogMap = Dictionary(uniqueKeysWithValues: cat.detectors.map { ($0.id, $0) })
                }
                let session = try engine.textSession(policy: buildPolicy())
                do {
                    if mode == "evaluate" {
                        report = try await session.evaluateReport(inputText)
                        redactedText = nil
                        apiUsed = "GuardTextSession.evaluateReport()"
                    } else if mode == "redact" {
                        let outcome = try await session.redact(inputText)
                        report = outcome.report
                        redactedText = outcome.redactedText
                        apiUsed = "GuardTextSession.redact()"
                    } else {
                        let returned: String? = try await session.submitReturning(inputText) { checked in
                            "\(checked.utf8.count) UTF-8 bytes"
                        }
                        report = try await session.evaluateReport(inputText)
                        redactedText = nil
                        apiUsed = "GuardTextSession.submitReturning()"
                        submitNote = returned != nil ? "callback invoked (\(returned!))" : "callback held"
                    }
                    await session.close()
                } catch {
                    await session.close()
                    throw error
                }
                await engine.shutdown()
            } catch {
                await engine.shutdown()
                throw error
            }
        } catch let err as GuardError {
            report = nil
            redactedText = nil
            errorMessage = "GuardError: \(err)"
        } catch {
            report = nil
            redactedText = nil
            errorMessage = "Unexpected error."
        }
    }
}
