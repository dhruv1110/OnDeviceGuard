import XCTest
@testable import ondevice_guard

final class RunnerTests: XCTestCase {
    func testEveryDetectorAndActionKeepsItsMeaning() {
        for value in GuardDetector.allCases {
            XCTAssertEqual(String(describing: value), String(describing: value.nativeValue))
            XCTAssertEqual(value, value.nativeValue.flutterValue)
        }
        for value in GuardAction.allCases {
            XCTAssertEqual(String(describing: value), String(describing: value.nativeValue))
            XCTAssertEqual(value, value.nativeValue.flutterValue)
        }
        for value in GuardUnavailable.allCases {
            XCTAssertEqual(String(describing: value), String(describing: value.nativeValue))
        }
    }

    func testEveryResultEnumKeepsItsMeaning() {
        let statuses: [Status] = [.complete, .incomplete, .canceled, .failed]
        let coverage: [CoverageState] = [.completed, .skipped, .limitExceeded, .failed, .canceled]
        let acknowledgements: [CancelAck] = [.requested, .alreadyTerminal]
        XCTAssertEqual(statuses.count, GuardStatus.allCases.count)
        XCTAssertEqual(coverage.count, GuardCoverageState.allCases.count)
        XCTAssertEqual(acknowledgements.count, GuardCancelAck.allCases.count)
        for value in statuses {
            XCTAssertEqual(String(describing: value), String(describing: value.flutterValue))
        }
        for value in coverage {
            XCTAssertEqual(String(describing: value), String(describing: value.flutterValue))
        }
        for value in acknowledgements {
            XCTAssertEqual(String(describing: value), String(describing: value.flutterValue))
        }
    }
}
