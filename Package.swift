// swift-tools-version: 5.9
import PackageDescription
import Foundation
let releaseVersion = "0.1.0-beta.1"
let releaseChecksum = "437cb727c3ddd9ad83a3a3ab2733f6da6d1a2a7ecbc6a7ba8d80a7b5a903ba6f"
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
        .target(name: "OnDeviceGuard", dependencies: ["OnDeviceGuardFFI"], path: "generated", exclude: ["OnDeviceGuardFFI.h", "OnDeviceGuardFFI.modulemap"] + languageExcludes, sources: ["OnDeviceGuard.swift", "NoticeAccess.swift", "TextAccess.swift"], resources: [.process("PrivacyInfo.xcprivacy"), .process("ThirdPartyNotices.txt")]),
        .testTarget(name: "OnDeviceGuardTests", dependencies: ["OnDeviceGuard"], path: "native/apple/Tests")
    ]
)
