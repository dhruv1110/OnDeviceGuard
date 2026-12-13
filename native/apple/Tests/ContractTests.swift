import XCTest
@testable import OnDeviceGuard
final class ContractTests: XCTestCase {
    func testTextPreflight() async throws {
        let engine = try GuardEngine(limits: nil)
        XCTAssertThrowsError(try engine.captureText(String(repeating: "€", count: 100000)))
        let snapshot = try engine.captureText("😀 4111111111111111")
        snapshot.release(); await engine.shutdown()
    }
    func testBundledNotices() throws {
        let text = try thirdPartyNotices()
        XCTAssertTrue(text.contains("OnDeviceGuard third-party notices"))
        XCTAssertTrue(text.contains("MPL-2.0"))
    }

    func testSharedCorpus() async throws {
        struct Corpus: Decodable { let cases: [Case] }
        struct Case: Decodable { let id: String; let text: String; let status: String; let action: String; let detectors: [String]; let redacted: String? }
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<4 { root.deleteLastPathComponent() }
        let corpus = try JSONDecoder().decode(Corpus.self, from: Data(contentsOf: root.appendingPathComponent("fixtures/contract-v1.json")))
        let engine = try GuardEngine(limits: nil); let policy = try engine.validatePolicy(policy: defaultPolicy())
        for c in corpus.cases {
            let snapshot = try engine.captureUtf16(input: Array(c.text.utf16)); let job = try engine.startText(snapshot: snapshot, policy: policy)
            let r = try await job.result()
            XCTAssertEqual(String(describing: r.status), c.status, c.id); XCTAssertEqual(String(describing: r.action), c.action, c.id)
            XCTAssertEqual(r.findings.map { String(describing: $0.detector) }.sorted(), c.detectors.sorted(), c.id)
            if let text = c.redacted { XCTAssertEqual(try job.readRedactedText(), text, c.id) }
            else { XCTAssertThrowsError(try job.readRedactedText(), c.id) }
            job.release(); snapshot.release()
        }
        await engine.shutdown()
    }
    func testSharedCoreAndLifetime() async throws {
        let engine = try GuardEngine(limits: nil)
        let policy = try engine.validatePolicy(policy: defaultPolicy())
        let snapshot = try engine.captureUtf16(input: Array("😀 4111111111111111".utf16))
        let job = try engine.startText(snapshot: snapshot, policy: policy)
        let result = try await job.result()
        XCTAssertEqual(result.status, .complete); XCTAssertEqual(result.action, .redact)
        XCTAssertEqual(result.findings.first?.startUtf8, 5)
        XCTAssertEqual(result.findings.first?.startUtf16, 3)
        XCTAssertEqual(try job.readRedactedText(), "😀 [REDACTED_PAYMENT_CARD]")
        let again = try await job.result(); XCTAssertEqual(again.evaluationId, result.evaluationId)
        snapshot.release(); job.release(); await engine.shutdown()
        XCTAssertThrowsError(try job.readRedactedText())
    }
    func testEncodingAndCancellation() async throws {
        let engine = try GuardEngine(limits: nil)
        XCTAssertThrowsError(try engine.captureUtf16(input: [0xd800]))
        let snapshot = try engine.captureUtf16(input: Array(String(repeating: "x", count: 250000).utf16))
        let job = try engine.startText(snapshot: snapshot, policy: engine.validatePolicy(policy: defaultPolicy()))
        let ack = job.cancel(); let result = try await job.result()
        if ack == .requested { XCTAssertEqual(result.status, .canceled) }
        await engine.shutdown()
    }
}

extension ContractTests {
    func testVersionedPackCorpus() async throws {
        struct Corpus: Decodable { let cases: [Case] }
        struct Case: Decodable {
            let id, text, pack, status, action: String
            let detectors: [String]
            let redacted: String?
        }
        struct Report: Decodable {
            struct Finding: Decodable { let detector: String }
            let status, action: String
            let findings: [Finding]
            let canSubmit: Bool
        }
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<4 { root.deleteLastPathComponent() }
        let data = try Data(contentsOf: root.appendingPathComponent("fixtures/contract-v2.json"))
        let corpus = try JSONDecoder().decode(Corpus.self, from: data)
        let engine = try GuardEngine(limits: nil)
        do {
            for c in corpus.cases {
                let session = try engine.textSession(packs: [c.pack])
                let job = try await session.start(c.text)
                defer { job.release() }
                let wire = try await job.packReport()
                let report = try JSONDecoder().decode(Report.self, from: Data(wire.utf8))
                XCTAssertEqual(report.status, c.status, c.id)
                XCTAssertEqual(report.action, c.action, c.id)
                XCTAssertEqual(report.findings.map(\.detector), c.detectors, c.id)
                XCTAssertEqual(report.canSubmit, c.action == "allow", c.id)
                XCTAssertEqual(try? job.readRedactedText(), c.redacted, c.id)
                await session.close()
            }
        } catch {
            await engine.shutdown()
            throw error
        }
        await engine.shutdown()
    }
}
