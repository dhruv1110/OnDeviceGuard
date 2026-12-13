import Foundation
import XCTest
@testable import OnDeviceGuard

final class DeveloperNoticeTests: XCTestCase {
    func testFreshProcessNoticeMatchesHostBuildMode() async throws {
        let childFlag = "ONDEVICE_GUARD_SWIFT_NOTICE_TEST_CHILD"
        if ProcessInfo.processInfo.environment[childFlag] != nil {
            let silent = try GuardEngine(limits: nil, showDeveloperNotice: false)
            await silent.shutdown()
            for _ in 0..<4 {
                let engine = try GuardEngine(limits: nil)
                await engine.shutdown()
            }
            return
        }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
        process.arguments = [
            "-XCTest",
            "OnDeviceGuardTests.DeveloperNoticeTests/testFreshProcessNoticeMatchesHostBuildMode",
            Bundle(for: DeveloperNoticeTests.self).bundlePath,
        ]
        var environment = ProcessInfo.processInfo.environment.filter {
            ["PATH", "HOME", "TMPDIR", "SDKROOT", "DYLD_FRAMEWORK_PATH", "DYLD_LIBRARY_PATH"].contains($0.key)
        }
        environment[childFlag] = "1"
        process.environment = environment
        let stdout = Pipe()
        let stderr = Pipe()
        process.standardOutput = stdout
        process.standardError = stderr
        try process.run()
        let text = String(decoding: stdout.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
            + String(decoding: stderr.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            XCTFail("Notice subprocess failed with status \(process.terminationStatus)")
            return
        }
        #if DEBUG
        XCTAssertEqual(text.components(separatedBy: "[OnDeviceGuard]").count - 1, 1, text)
        XCTAssertTrue(text.contains("https://tinyurl.com/ondeviceguard-feedback"), text)
        #else
        XCTAssertFalse(text.contains("[OnDeviceGuard]"), text)
        #endif
    }
}
