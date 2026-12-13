// swift-tools-version:5.10
// The app's networking, models, formatting and translations. Foundation only, so it
// builds and tests on Linux as well as on Apple platforms.
import PackageDescription

let package = Package(
    name: "GXKit",
    defaultLocalization: "en",
    platforms: [.iOS(.v17), .macOS(.v14), .watchOS(.v10)],
    products: [.library(name: "GXKit", targets: ["GXKit"])],
    targets: [
        .target(name: "GXKit", resources: [.copy("Resources/strings")]),
        .testTarget(name: "GXKitTests", dependencies: ["GXKit"]),
    ]
)
