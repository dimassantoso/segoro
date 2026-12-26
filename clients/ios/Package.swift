// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "SegoroTerminal",
    platforms: [
        .iOS(.v17),
        // Required for SwiftPM manifest validation on macOS hosts (Citadel requires macOS 14+).
        .macOS(.v14),
    ],
    products: [
        .executable(name: "Segoro", targets: ["Segoro"]),
    ],
    dependencies: [
        .package(url: "https://github.com/orlandos-nl/Citadel.git", from: "0.12.1"),
        .package(url: "https://github.com/apple/swift-nio.git", from: "2.81.0"),
        .package(url: "https://github.com/Wellz26/swift-nio-ssh.git", "0.3.4"..<"0.4.0"),
        .package(url: "https://github.com/apple/swift-crypto.git", from: "3.12.3"),
    ],
    targets: [
        .target(
            name: "SegoroCore",
            path: "SegoroCore",
            publicHeadersPath: "include"
        ),
        .executableTarget(
            name: "Segoro",
            dependencies: [
                "SegoroCore",
                .product(name: "Citadel", package: "Citadel"),
                .product(name: "NIO", package: "swift-nio"),
                .product(name: "NIOSSH", package: "swift-nio-ssh"),
                .product(name: "Crypto", package: "swift-crypto"),
            ],
            path: "Sources"
        ),
    ]
)
