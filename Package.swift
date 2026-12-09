// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "ScreenC4",
    platforms: [.macOS(.v15)],
    targets: [
        .executableTarget(
            name: "ScreenC4",
            path: "Sources/ScreenC4",
            swiftSettings: [.swiftLanguageMode(.v5)]
        )
    ]
)
