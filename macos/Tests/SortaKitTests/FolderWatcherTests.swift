import Foundation
@testable import SortaKit
import Testing

@MainActor
struct FolderWatcherTests {
    @Test func settleChangesAndRejectReplacedDirectory() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let moved = folder.appendingPathExtension("moved")
        let fm = FileManager.default
        try fm.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: folder); try? fm.removeItem(at: moved) }
        let old = folder.appendingPathComponent("old")
        try Data().write(to: old)
        var arrivals = Arrivals(previous: try FolderSnapshot(url: folder))
        let file = folder.appendingPathComponent("new")
        try Data("a".utf8).write(to: file)
        try Data("changed".utf8).write(to: old)
        try Data().write(to: folder.appendingPathComponent("partial.part"))
        try fm.createSymbolicLink(at: folder.appendingPathComponent("alias"), withDestinationURL: old)
        #expect(try arrivals.update(FolderSnapshot(url: folder), settled: false).isEmpty)
        try Data("growing".utf8).write(to: file)
        #expect(try arrivals.update(FolderSnapshot(url: folder), settled: true).isEmpty)
        let stable = try arrivals.update(FolderSnapshot(url: folder), settled: true)
        #expect(Array(stable.keys) == ["new"])
        try fm.moveItem(at: folder, to: moved)
        try fm.createDirectory(at: folder, withIntermediateDirectories: true)
        #expect(throws: CocoaError.self) { _ = try arrivals.update(FolderSnapshot(url: folder), settled: true) }
    }

    @Test func multipleBookmarksWatchOnlyWhileEnabled() async throws {
        guard let helper = ProcessInfo.processInfo.environment["SORTA_TEST_ENGINE"] else { return }
        let fm = FileManager.default
        let suite = "sorta-watch-" + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        let base = fm.temporaryDirectory.appendingPathComponent(suite)
        defer { try? fm.removeItem(at: base); defaults.removePersistentDomain(forName: suite) }
        let store = FolderBookmarkStore(defaults: defaults)
        let folders = ["one", "two"].map { base.appendingPathComponent($0, isDirectory: true) }
        let engine = EngineClient(executableURL: URL(fileURLWithPath: helper), launchArguments: [
            "--data-dir", base.appendingPathComponent("state").path,
            "--cache-dir", base.appendingPathComponent("cache").path,
            "--global-config", base.appendingPathComponent("global").path])
        let watcher = FolderWatcher(defaults: defaults, engine: engine, delay: .milliseconds(150))
        for url in folders {
            try fm.createDirectory(at: url.appendingPathComponent(".sorta"), withIntermediateDirectories: true)
            try Data("rules:\n  - folder: Sorted\n    catch_all: true\n".utf8).write(to: url.appendingPathComponent(".sorta/config"))
            try Data().write(to: url.appendingPathComponent("old.txt"))
            try store.add(url)
        }
        watcher.sync(store)
        #expect(watcher.enabled.isEmpty)
        for (folder, url) in zip(store.folders, folders) {
            watcher.setEnabled(true, id: folder.id, url: url)
        }
        #expect(FolderWatcher(defaults: defaults).enabled == watcher.enabled)
        try await Task.sleep(for: .milliseconds(400))
        for url in folders { try Data("hello".utf8).write(to: url.appendingPathComponent("New File.txt")) }
        for _ in 0..<100 {
            if watcher.lastMove.count == 2 || !watcher.errors.isEmpty { break }
            try await Task.sleep(for: .milliseconds(100))
        }
        #expect(watcher.errors.isEmpty)
        #expect(watcher.lastMove.count == 2)
        for url in folders {
            #expect(fm.fileExists(atPath: url.appendingPathComponent("Sorted/New File.txt").path))
            #expect(fm.fileExists(atPath: url.appendingPathComponent("old.txt").path))
        }
        watcher.setEnabled(false, id: store.folders[0].id, url: folders[0])
        store.remove(store.folders[1])
        watcher.sync(store)
        #expect(watcher.enabled.isEmpty)
        for url in folders { try Data().write(to: url.appendingPathComponent("stay.txt")) }
        try await Task.sleep(for: .milliseconds(400))
        for url in folders { #expect(fm.fileExists(atPath: url.appendingPathComponent("stay.txt").path)) }
        await watcher.shutdown()
    }
}
