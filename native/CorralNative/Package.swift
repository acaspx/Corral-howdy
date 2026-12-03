// swift-tools-version: 6.2
// CorralNative: macOS-only surfaces for Corral (the liquid-glass corral, hover cards,
// trace tree, actionable notifications, Touch ID). Linked into the Tauri app via swift-rs (Spike S1).
//
// Build with Xcode / xcodebuild, not bare `swift build`: SwiftPM's command-line driver
// does not run the Metal toolchain, so the .metallib would be missing.

import Foundation
import PackageDescription

/// This folder, so the eval's linker flags name its Info.plist wherever the build runs.
let packageFolder = URL(fileURLWithPath: #filePath).deletingLastPathComponent().path

/// Where a release build leaves what Shortcuts' metadata step reads (Spike S7): the compiler's
/// constant values for the App Intents types, in `Support/`, a folder every build has (the
/// compiler doesn't make one). `Support/appintents-metadata.sh` turns them into
/// `Metadata.appintents` for the app bundle. Release only: it needs one output for the whole
/// module, and `just dev` never bundles.
let appIntentsConstants = "\(packageFolder)/Support/CorralNative.swiftconstvalues"

let package = Package(
    name: "CorralNative",
    platforms: [.macOS(.v26)],   // Corral requires macOS 26 so system Liquid Glass is always available (ADR-011)
    products: [
        .library(name: "CorralNative", type: .static, targets: ["CorralNative"]),
        // Try the corral on your own desktop with fake agents (no Rust core). See README.md.
        .executable(name: "CorralPlayground", targets: ["CorralPlayground"]),
        // The nightly voice eval (M6's exit, ADR-018): WER on the command phrase set.
        .executable(name: "CorralVoiceEval", targets: ["CorralVoiceEval"]),
    ],
    targets: [
        .target(
            name: "CorralNative",
            resources: [.process("Corral/CorralGlass.metal")],
            swiftSettings: [.unsafeFlags([
                "-emit-const-values-path", appIntentsConstants,
                "-Xfrontend", "-const-gather-protocols-file",
                "-Xfrontend", "\(packageFolder)/Support/appintents-protocols.json",
            ], .when(configuration: .release))]
        ),
        .executableTarget(name: "CorralPlayground", dependencies: ["CorralNative"]),
        .executableTarget(
            name: "CorralVoiceEval",
            dependencies: ["CorralNative"],
            // Apple's speech models are reserved per bundle identifier: embed one in the tool.
            linkerSettings: [.unsafeFlags([
                "-Xlinker", "-sectcreate", "-Xlinker", "__TEXT", "-Xlinker", "__info_plist",
                "-Xlinker", "\(packageFolder)/Support/CorralVoiceEval-Info.plist",
            ])]
        ),
        .testTarget(name: "CorralNativeTests", dependencies: ["CorralNative"]),
    ]
)
