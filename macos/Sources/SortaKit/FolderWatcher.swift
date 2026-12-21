import Combine
import Darwin
import Foundation

struct WatchedFile: Equatable, Sendable {
    let device: UInt64
    let inode: UInt64
    let size: Int64
    let modified: Int64

    init(_ info: stat) {
        device = UInt64(UInt32(bitPattern: info.st_dev))
        inode = info.st_ino
        size = info.st_size
        modified = Int64(info.st_mtimespec.tv_sec) * 1_000_000_000 + Int64(info.st_mtimespec.tv_nsec)
    }

    var json: JSONValue {
        .object(["device": .unsigned(device), "inode": .unsigned(inode),
                 "size": .integer(size), "mod_time": .integer(modified)])
    }
}

struct FolderSnapshot: Sendable {
    let root: WatchedFile
    var files: [String: WatchedFile] = [:]

    init(url: URL) throws {
        var info = stat()
        guard lstat(url.path, &info) == 0, info.st_mode & S_IFMT == S_IFDIR else {
            throw CocoaError(.fileReadNoSuchFile)
        }
        root = WatchedFile(info)
        for name in try FileManager.default.contentsOfDirectory(atPath: url.path) {
            guard !name.hasPrefix("."), !name.hasSuffix("~"),
                  !["tmp","part","partial","crdownload","download","icloud"].contains((name as NSString).pathExtension.lowercased()),
                  lstat(url.appendingPathComponent(name).path, &info) == 0,
                  info.st_mode & S_IFMT == S_IFREG else { continue }
            files[name] = WatchedFile(info)
        }
    }
}

// Baseline entries never become candidates just because their contents change.
struct Arrivals {
    var previous: FolderSnapshot
    var pending: [String: WatchedFile] = [:]
    mutating func update(_ next: FolderSnapshot, settled: Bool) throws -> [String: WatchedFile] {
        guard previous.root.device == next.root.device, previous.root.inode == next.root.inode else {
            throw CocoaError(.fileReadNoSuchFile)
        }
        var ready: [String: WatchedFile] = [:]
        pending = pending.filter { next.files[$0.key] != nil }
        for (name, file) in next.files {
            if settled && pending[name] == file {
                ready[name] = file
                pending[name] = nil
            } else if pending[name] != nil || previous.files[name] == nil {
                pending[name] = file
            }
        }
        previous = next
        return ready
    }
}

@MainActor
public final class FolderWatcher: ObservableObject {
    @Published public private(set) var enabled: Set<UUID>
    @Published public private(set) var errors: [UUID: String] = [:]
    @Published public private(set) var lastMove: [UUID: Date] = [:]
    private let defaults: UserDefaults
    private let engine: EngineClient
    private let delay: Duration
    private static let key = "com.sorta.autoSort.v1"
    private var jobs: [UUID: Task<Void, Never>] = [:]
    private var generations: [UUID: UUID] = [:]
    private var sorting = false
    private var waiting: [CheckedContinuation<Void, Never>] = []
    private var inflight: [UUID: String] = [:]

    public init(defaults: UserDefaults = .standard, engine: EngineClient = EngineClient(),
                delay: Duration = .seconds(5)) {
        self.defaults = defaults
        self.engine = engine
        self.delay = delay
        enabled = Set((defaults.stringArray(forKey: Self.key) ?? []).compactMap(UUID.init(uuidString:)))
    }

    public func sync(_ bookmarks: FolderBookmarkStore) {
        for id in enabled.subtracting(bookmarks.folders.map(\.id)) { disable(id) }
        for folder in bookmarks.folders where enabled.contains(folder.id) && jobs[folder.id] == nil {
            start(folder.id, url: bookmarks.resolve(folder))
        }
    }

    public func setEnabled(_ on: Bool, id: UUID, url: URL) {
        if on {
            enabled.insert(id)
            persist()
            start(id, url: url)
        } else { disable(id) }
    }

    private func persist() { defaults.set(enabled.map(\.uuidString), forKey: Self.key) }

    private func disable(_ id: UUID) {
        enabled.remove(id)
        persist()
        generations[id] = nil
        jobs.removeValue(forKey: id)?.cancel()
        if let requestID = inflight.removeValue(forKey: id) {
            Task { try? await engine.cancel(jobID: nil, requestID: requestID) }
        }
        errors[id] = nil
        lastMove[id] = nil
    }

    public func shutdown() async {
        generations.removeAll()
        for job in jobs.values { job.cancel() }
        jobs.removeAll()
        for requestID in inflight.values { try? await engine.cancel(jobID: nil, requestID: requestID) }
        await engine.shutdown(gracefulTimeout: 10)
    }

    private func start(_ id: UUID, url: URL?) {
        guard jobs[id] == nil else { return }
        guard let url else { errors[id] = "Choose this folder again to restore access."; return }
        let generation = UUID()
        generations[id] = generation
        jobs[id] = Task {
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            do {
                try await watch(url, id: id, generation: generation)
            } catch {
                if generations[id] == generation {
                    errors[id] = error.localizedDescription
                    jobs[id] = nil
                }
            }
        }
    }

    private func watch(_ url: URL, id: UUID, generation: UUID) async throws {
        let fd = open(url.path, O_EVTONLY | O_NOFOLLOW | O_DIRECTORY | O_CLOEXEC)
        guard fd >= 0 else { throw CocoaError(.fileReadNoPermission) }
        let source = DispatchSource.makeFileSystemObjectSource(fileDescriptor: fd,
            eventMask: [.write, .rename, .delete, .revoke], queue: .global(qos: .utility))
        let (events, signal) = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
        source.setEventHandler { @Sendable in signal.yield(()) }
        source.setCancelHandler { @Sendable in close(fd); signal.finish() }
        source.resume()
        defer { source.cancel() }
        var arrivals = Arrivals(previous: try await snapshot(url))
        var info = stat()
        guard fstat(fd, &info) == 0, info.st_ino == arrivals.previous.root.inode,
              UInt64(UInt32(bitPattern: info.st_dev)) == arrivals.previous.root.device else {
            throw CocoaError(.fileReadNoSuchFile)
        }
        guard generations[id] == generation else { return }
        errors[id] = nil
        signal.yield(())
        for await _ in events {
            try Task.checkCancellation()
            _ = try arrivals.update(await snapshot(url), settled: false)
            while !arrivals.pending.isEmpty {
                try await Task.sleep(for: delay)
                let ready = try arrivals.update(await snapshot(url), settled: true)
                var batch: [String: JSONValue] = [:]
                for (name, file) in ready {
                    batch[name] = file.json
                    if batch.count == 100 {
                        try await sort(batch, root: arrivals.previous.root, url: url, id: id, generation: generation)
                        batch.removeAll()
                    }
                }
                if !batch.isEmpty {
                    try await sort(batch, root: arrivals.previous.root, url: url, id: id, generation: generation)
                }
            }
        }
    }

    private func snapshot(_ url: URL) async throws -> FolderSnapshot {
        try await Task.detached(priority: .utility) { try FolderSnapshot(url: url) }.value
    }

    private func sort(_ files: [String: JSONValue], root: WatchedFile, url: URL, id: UUID, generation: UUID) async throws {
        // Each watcher observes independently. The helper accepts one job at a time.
        if sorting { await withCheckedContinuation { waiting.append($0) } }
        sorting = true
        defer {
            if waiting.isEmpty { sorting = false }
            else { waiting.removeFirst().resume() }
        }
        try Task.checkCancellation()
        let request = try await engine.request("auto_sort", params: [
            "root": .string(url.path), "device": .unsigned(root.device), "inode": .unsigned(root.inode), "files": .object(files)
        ])
        guard generations[id] == generation else {
            try? await engine.cancel(jobID: nil, requestID: request.requestID)
            return
        }
        inflight[id] = request.requestID
        defer { if inflight[id] == request.requestID { inflight[id] = nil } }
        for try await event in request.events {
            guard generations[id] == generation else { return }
            if event.event == "completed" {
                struct Result: Decodable { let moved: Int }
                if try event.decodeResult(Result.self).moved > 0 { lastMove[id] = Date() }
                return
            }
            if event.event == "failed" {
                throw EngineProtocolError.invalidState(event.error?.message ?? "Couldn’t sort new files.")
            }
        }
        throw EngineProtocolError.invalidState("Auto-Sort stopped unexpectedly.")
    }
}
