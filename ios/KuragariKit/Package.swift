// swift-tools-version: 6.0

import PackageDescription

// The Rust side of the app (crates/ffi). scripts/ios-rust.sh writes both the
// library and the Swift file in Sources: run it before opening the project.
let package = Package(
    name: "KuragariKit",
    platforms: [.iOS(.v18)],
    products: [.library(name: "KuragariKit", targets: ["KuragariKit"])],
    targets: [
        .binaryTarget(name: "KuragariRust", path: "KuragariRust.xcframework"),
        .target(
            name: "KuragariKit",
            dependencies: ["KuragariRust"],
            linkerSettings: [
                .linkedFramework("CoreFoundation"),
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
            ]
        ),
    ],
    // What UniFFI writes isn't ready for Swift 6 mode.
    swiftLanguageModes: [.v5]
)
