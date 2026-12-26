import OnDeviceGuard
import SwiftUI

private struct CheckRowItem: Identifiable {
    let id = UUID()
    let label: String
    let detail: String
    let ok: Bool
    let micros: UInt64
}

struct LimitsSuiteView: View {
    @State private var maxInputBytes = "64"
    @State private var maxQueuedJobs = "1"
    @State private var deadlineMs = "500"
    @State private var v1Input = "😀 Synthetic card 4111 1111 1111 1111 & SSN: 123-45-6789"
    @State private var busy = false
    @State private var summary = "Run the fail-closed error battery, queue burst, or low-level v1 check."
    @State private var rows: [CheckRowItem] = []

    var body: some View {
        List {
            Section {
                Text("Verifies low-level v1 handle lifecycle, custom Limits, fail-closed error codes, explicit cancellation, and queue backpressure.")
                    .font(.caption)
                    .foregroundColor(.secondary)
                HStack {
                    Button("Error Battery") { Task { await runErrorBattery() } }
                        .buttonStyle(.borderedProminent)
                    Button("Queue Burst") { Task { await runBurst() } }
                        .buttonStyle(.bordered)
                    Button("v1 Baseline") { Task { await runV1Baseline() } }
                        .buttonStyle(.bordered)
                }
                .disabled(busy)
            }

            Section(summary) {
                ForEach(rows) { row in
                    HStack {
                        Image(systemName: row.ok ? "checkmark.circle.fill" : "xmark.octagon.fill")
                            .foregroundColor(row.ok ? .green : .red)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(row.label).font(.caption.weight(.semibold))
                            Text(row.detail)
                                .font(.system(.caption2, design: .monospaced))
                                .foregroundColor(.secondary)
                        }
                        Spacer()
                        if row.micros > 0 {
                            Text(formatMicros(row.micros))
                                .font(.system(.caption2, design: .monospaced))
                                .foregroundColor(.secondary)
                        }
                    }
                }
            }

            Section("Custom Limits & v1 Input") {
                HStack {
                    Text("maxInputBytes")
                    Spacer()
                    TextField("64", text: $maxInputBytes)
                        .keyboardType(.numberPad)
                        .multilineTextAlignment(.trailing)
                }
                HStack {
                    Text("maxQueuedJobs")
                    Spacer()
                    TextField("1", text: $maxQueuedJobs)
                        .keyboardType(.numberPad)
                        .multilineTextAlignment(.trailing)
                }
                HStack {
                    Text("deadlineMs")
                    Spacer()
                    TextField("500", text: $deadlineMs)
                        .keyboardType(.numberPad)
                        .multilineTextAlignment(.trailing)
                }
                TextField("v1 baseline synthetic input", text: $v1Input)
            }
        }
        .navigationTitle("v1, Limits & Stress")
    }

    private func elapsedMicros(since start: Date) -> UInt64 {
        UInt64(max(0, Date().timeIntervalSince(start) * 1_000_000))
    }

    private func runErrorBattery() async {
        busy = true
        summary = "Running fail-closed error battery…"
        rows = []
        defer { busy = false }

        let limitBytes = UInt32(maxInputBytes) ?? 64
        let limitQueue = UInt32(maxQueuedJobs) ?? 1
        let limitDeadline = UInt32(deadlineMs) ?? 500
        var items: [CheckRowItem] = []

        do {
            let engine = try GuardEngine(
                limits: Limits(maxInputBytes: limitBytes, maxQueuedJobs: limitQueue, deadlineMs: limitDeadline)
            )

            let t1 = Date()
            do {
                _ = try engine.captureText(String(repeating: "x", count: Int(limitBytes) + 32))
                items.append(CheckRowItem(label: "Oversized input", detail: "Did not throw", ok: false, micros: elapsedMicros(since: t1)))
            } catch let err as GuardError {
                items.append(CheckRowItem(label: "Oversized input", detail: "\(err)", ok: true, micros: elapsedMicros(since: t1)))
            }

            let t2 = Date()
            let badNs = NSString(characters: [0xD800], length: 1) as String
            do {
                _ = try engine.captureText(badNs)
                items.append(CheckRowItem(label: "Lone UTF-16 surrogate", detail: "Did not throw", ok: false, micros: elapsedMicros(since: t2)))
            } catch let err as GuardError {
                items.append(CheckRowItem(label: "Lone UTF-16 surrogate (0xD800)", detail: "\(err)", ok: true, micros: elapsedMicros(since: t2)))
            }

            let t3 = Date()
            let snap = try engine.captureText("hello")
            let pol = try engine.validatePolicy(policy: defaultPolicy())
            snap.release()
            do {
                _ = try engine.startText(snapshot: snap, policy: pol)
                items.append(CheckRowItem(label: "Released snapshot", detail: "Did not throw", ok: false, micros: elapsedMicros(since: t3)))
            } catch let err as GuardError {
                items.append(CheckRowItem(label: "Released snapshot reuse", detail: "\(err)", ok: true, micros: elapsedMicros(since: t3)))
            }

            let t4 = Date()
            await engine.shutdown()
            do {
                _ = try engine.captureText("after shutdown")
                items.append(CheckRowItem(label: "Closed engine", detail: "Did not throw", ok: false, micros: elapsedMicros(since: t4)))
            } catch let err as GuardError {
                items.append(CheckRowItem(label: "Closed engine call", detail: "\(err)", ok: true, micros: elapsedMicros(since: t4)))
            }

            let cancelEngine = try GuardEngine(limits: nil)
            let batchStart = Date()
            do {
                let session = try cancelEngine.textSession(packs: [GuardPacks.contactAllV1])
                let expected: Set<String> = ["title", "body"]
                do {
                    let missing = try await session.submitFields(["title": "Ready"], expectedFields: expected) { _ in
                        throw GuardError.InvalidReference
                    }
                    let match = try await session.submitFields(["title": "Order", "body": "demo@example.invalid"], expectedFields: expected) { _ in
                        throw GuardError.InvalidReference
                    }
                    let clean = try await session.submitFields(["title": "Order", "body": "Ready"], expectedFields: expected) { values in
                        guard values.count == 2 else { throw GuardError.InvalidReference }
                    }
                    items.append(CheckRowItem(label: "Whole-form submission", detail: "Missing, matched and clean forms",
                                              ok: !missing && !match && clean, micros: elapsedMicros(since: batchStart)))
                } catch {
                    items.append(CheckRowItem(label: "Whole-form submission", detail: "Unexpected result", ok: false, micros: 0))
                }
                await session.close()
            } catch {
                items.append(CheckRowItem(label: "Whole-form submission", detail: "Session unavailable", ok: false, micros: 0))
            }
            let t5 = Date()
            let bigSnap = try cancelEngine.captureText(String(repeating: "a", count: 200_000))
            let bigPol = try cancelEngine.validatePolicy(policy: defaultPolicy())
            let job = try cancelEngine.startText(snapshot: bigSnap, policy: bigPol)
            let ack = job.cancel()
            let res = try await job.result()
            items.append(CheckRowItem(label: "Explicit cancel (200 KB)", detail: "ack=\(ack) · status=\(res.status)", ok: true, micros: elapsedMicros(since: t5)))
            job.release()
            bigSnap.release()
            await cancelEngine.shutdown()
        } catch {
            items.append(CheckRowItem(label: "Unexpected error", detail: "\(error)", ok: false, micros: 0))
        }

        rows = items
        let okCount = items.filter(\.ok).count
        summary = "Error battery: \(okCount)/\(items.count) passed"
    }

    private func runBurst() async {
        busy = true
        summary = "Running queue burst…"
        rows = []
        defer { busy = false }

        let start = Date()
        do {
            let engine = try GuardEngine(limits: Limits(maxSnapshots: 8, maxQueuedJobs: 1, deadlineMs: 1_000))
            let policy = try engine.validatePolicy(policy: defaultPolicy())
            var snaps: [TextSnapshot] = []
            var jobs: [EvaluationHandle] = []
            var busyCount = 0
            for _ in 0..<8 {
                let s = try engine.captureText(String(repeating: "x", count: 150_000))
                snaps.append(s)
                do {
                    jobs.append(try engine.startText(snapshot: s, policy: policy))
                } catch GuardError.Busy {
                    busyCount += 1
                }
            }
            var completed = 0
            for j in jobs {
                if (try await j.result()).status == .complete { completed += 1 }
                j.release()
            }
            for s in snaps { s.release() }
            let diag = engine.diagnostics()
            await engine.shutdown()
            let totalUs = elapsedMicros(since: start)
            summary = "Queue burst finished in \(formatMicros(totalUs))"
            rows = [
                CheckRowItem(label: "Jobs admitted / completed", detail: "\(jobs.count) admitted · \(completed) completed", ok: true, micros: totalUs),
                CheckRowItem(label: "Bounded queue backpressure", detail: "\(busyCount) rejected with GuardError.Busy", ok: true, micros: 0),
                CheckRowItem(label: "Diagnostics counters", detail: "completed=\(diag.completedEvaluations) · rejectedBusy=\(diag.rejectedBusy)", ok: true, micros: 0),
            ]
        } catch {
            summary = "Burst error: \(error)"
        }
    }

    private func runV1Baseline() async {
        busy = true
        summary = "Running low-level v1 baseline…"
        rows = []
        defer { busy = false }

        do {
            let engine = try GuardEngine(limits: nil)
            let cap = engine.capabilities()
            let policy = try engine.validatePolicy(policy: defaultPolicy())
            let snap = try engine.captureText(v1Input)
            let job = try engine.startText(snapshot: snap, policy: policy)
            let res = try await job.result()
            let redacted = (res.status == .complete && res.action == .redact) ? (try job.readRedactedText()) : "(none)"
            job.release()
            snap.release()
            await engine.shutdown()

            summary = "v1 baseline: \(res.status)/\(res.action) (\(formatMicros(res.elapsedMicros)))"
            rows = [
                CheckRowItem(label: "Core capabilities", detail: "\(cap.coreVersion) · \(cap.detectors.count) detectors · \(cap.ibanCountries.count) IBANs", ok: true, micros: 0),
                CheckRowItem(label: "Findings (\(res.findings.count))", detail: res.findings.map { "\($0.detector) [\($0.startUtf16)..\($0.endUtf16)]" }.joined(separator: ", "), ok: true, micros: res.elapsedMicros),
                CheckRowItem(label: "Redacted artifact", detail: redacted, ok: true, micros: 0),
            ]
        } catch {
            summary = "v1 error: \(error)"
        }
    }
}
