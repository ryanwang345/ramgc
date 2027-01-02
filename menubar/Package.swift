// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "VitalsMenu",
    platforms: [
        .macOS(.v14),
    ],
    products: [
        .executable(name: "VitalsMenu", targets: ["VitalsMenu"]),
    ],
    targets: [
        .executableTarget(
            name: "VitalsMenu",
            path: "Sources"
        ),
    ]
)
