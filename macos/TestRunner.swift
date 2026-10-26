import Testing

/// Command-line runner used on Command Line Tools installs, where SwiftPM's
/// XCTest bundle launcher is unavailable. The test declarations live in the
/// normal SortaKitTests target; this file is compiled only by scripts/test-swift.sh.
@main
struct SortaSwiftTestRunner {
    static func main() async {
        await Testing.__swiftPMEntryPoint() as Never
    }
}
