// swift-tools-version: 6.0
import PackageDescription
import Foundation

let developerDirectory = ProcessInfo.processInfo.environment["DEVELOPER_DIR"]
    ?? (FileManager.default.fileExists(atPath: "/Applications/Xcode.app/Contents/Developer")
        ? "/Applications/Xcode.app/Contents/Developer"
        : "/Library/Developer/CommandLineTools")
let candidateTestingPaths = [
    "\(developerDirectory)/Platforms/MacOSX.platform/Developer/Library/Frameworks",
    "\(developerDirectory)/Library/Developer/Frameworks",
]
let testingFrameworkPath = candidateTestingPaths.first {
    FileManager.default.fileExists(atPath: "\($0)/Testing.framework")
}
let testingRuntimePath = testingFrameworkPath.map {
    URL(fileURLWithPath: $0).deletingLastPathComponent().appendingPathComponent("usr/lib").path
} ?? "\(developerDirectory)/usr/lib"
let testSwiftSettings: [SwiftSetting] = testingFrameworkPath.map { [.unsafeFlags(["-F", $0])] } ?? []
let testLinkerSettings: [LinkerSetting] = testingFrameworkPath.map {
    [.unsafeFlags(["-F", $0, "-Xlinker", "-rpath", "-Xlinker", $0, "-Xlinker", "-rpath", "-Xlinker", testingRuntimePath])]
} ?? []

let package = Package(
    name: "Sorta",
    platforms: [.macOS(.v14)],
    products: [
        .library(name: "SortaKit", targets: ["SortaKit"]),
        .executable(name: "SortaApp", targets: ["SortaApp"]),
    ],
    targets: [
        .target(name: "SortaKit"),
        .executableTarget(name: "SortaApp", dependencies: ["SortaKit"]),
        .testTarget(name: "SortaKitTests", dependencies: ["SortaKit"], swiftSettings: testSwiftSettings, linkerSettings: testLinkerSettings),
    ]
)
