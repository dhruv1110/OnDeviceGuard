// swift-tools-version: 5.9
import PackageDescription
import Foundation
let releaseVersion = "0.2.0-beta.1"
let releaseChecksum = "298b50b56ebb1b6686e6a43b4d6b309d9dbc49a6137695bc92a7b48fc17e5998"
let localArtifact = "artifacts/apple/OnDeviceGuardFFI.xcframework"
let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let languageExcludes = FileManager.default.fileExists(atPath: root.appendingPathComponent("generated/io").path) ? ["io"] : []
let nativeTarget: Target = FileManager.default.fileExists(atPath: root.appendingPathComponent(localArtifact).path)
    ? .binaryTarget(name: "OnDeviceGuardFFI", path: localArtifact)
    : .binaryTarget(name: "OnDeviceGuardFFI", url: "https://github.com/dhruv1110/OnDeviceGuard/releases/download/v\(releaseVersion)/OnDeviceGuardFFI-\(releaseVersion).xcframework.zip", checksum: releaseChecksum)
let package = Package(
    name: "OnDeviceGuard", platforms: [.iOS(.v15), .macOS(.v12)],
    products: [.library(name: "OnDeviceGuard", targets: ["OnDeviceGuard"])],
    targets: [
        nativeTarget,
        .target(name: "OnDeviceGuard", dependencies: ["OnDeviceGuardFFI"], path: "generated", exclude: ["OnDeviceGuardFFI.h", "OnDeviceGuardFFI.modulemap"] + languageExcludes, sources: ["OnDeviceGuard.swift", "NoticeAccess.swift", "TextAccess.swift", "PackAccess.swift", "PackIds.swift", "StreamAccess.swift", "EscalatorAccess.swift"], resources: [.process("PrivacyInfo.xcprivacy"), .process("ThirdPartyNotices.txt")], swiftSettings: [.define("DEBUG", .when(configuration: .debug))]),
        .testTarget(name: "OnDeviceGuardTests", dependencies: ["OnDeviceGuard"], path: "native/apple/Tests", swiftSettings: [.define("DEBUG", .when(configuration: .debug))])
    ]
)
