// swift-tools-version: 5.9
import PackageDescription
let package = Package(
    name: "OnDeviceGuard", platforms: [.iOS(.v15), .macOS(.v12)],
    products: [.library(name: "OnDeviceGuard", targets: ["OnDeviceGuard"])],
    targets: [
        .binaryTarget(name: "OnDeviceGuardFFI", path: "artifacts/apple/OnDeviceGuardFFI.xcframework"),
        .target(name: "OnDeviceGuard", dependencies: ["OnDeviceGuardFFI"], path: "generated", exclude: ["OnDeviceGuardFFI.h", "OnDeviceGuardFFI.modulemap", "io"], sources: ["OnDeviceGuard.swift"], resources: [.process("PrivacyInfo.xcprivacy")]),
        .testTarget(name: "OnDeviceGuardTests", dependencies: ["OnDeviceGuard"], path: "native/apple/Tests")
    ]
)
