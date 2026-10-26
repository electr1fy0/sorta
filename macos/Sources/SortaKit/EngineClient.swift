import Foundation
import Darwin

/// Owns one helper process and all protocol framing and request routing.
public actor EngineClient: EngineTransport {
    public static let maximumFrameBytes = 1_048_576
    private static let maximumBufferedChunks = 128
    private static let maximumBufferedResponses = 64
    private static let maximumStderrBytes = 65_536
    private static let maximumRecentTerminalIDs = 256
    private static let sensitiveParameterNames: Set<String> = ["api_key", "api_token", "access_token", "token", "password", "client_secret", "secret"]

    private struct PendingRequest {
        let continuation: AsyncThrowingStream<EngineResponse, Error>.Continuation
        var lastSequence: Int?
        var timeoutTask: Task<Void, Never>?
    }

    private let executableURL: URL
    private let launchArguments: [String]?
    private let requestTimeoutSeconds: TimeInterval
    private var process: Process?
    private var processGeneration: UUID?
    private var stdin: FileHandle?
    private var stdout: FileHandle?
    private var stderr: FileHandle?
    private var outputContinuation: AsyncStream<Data>.Continuation?
    private var outputReader: Task<Void, Never>?
    private var pending: [String: PendingRequest] = [:]
    private var partialFrame = Data()
    private var stderrTail = Data()
    private var knownSecrets: [String] = []
    private var recentTerminalIDs: [String] = []
    private var recentTerminalSet: Set<String> = []
    private var stopped = false

    /// `executableURL` is injectable for protocol tests. Production resolves the helper
    /// inside `Sorta.app/Contents/Helpers` and never searches PATH or launches a shell.
    public init(executableURL: URL? = nil, launchArguments: [String]? = nil, requestTimeoutSeconds: TimeInterval = 300) {
        self.requestTimeoutSeconds = max(0.01, requestTimeoutSeconds)
        self.launchArguments = launchArguments
        // Pipe writes to an exited child can raise SIGPIPE before Foundation
        // reports EPIPE. Ignore it process-wide so helper restarts remain local.
        _ = signal(SIGPIPE, SIG_IGN)
        if let executableURL {
            self.executableURL = executableURL
        } else {
            #if DEBUG
            if let developmentPath = ProcessInfo.processInfo.environment["SORTA_ENGINE_PATH"], !developmentPath.isEmpty {
                self.executableURL = URL(fileURLWithPath: developmentPath)
            } else {
                self.executableURL = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/sorta-engine")
            }
            #else
            self.executableURL = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/sorta-engine")
            #endif
        }
    }

    public func request(_ method: String, params: [String: JSONValue] = [:]) async throws -> EngineRequest {
        guard !stopped else { throw EngineProtocolError.processUnavailable("The engine client has shut down.") }
        try registerSecrets(in: params)
        try startIfNeeded()
        guard let launchID = processGeneration else { throw EngineProtocolError.processUnavailable("The engine is restarting.") }

        let requestID = UUID().uuidString.lowercased()
        let envelope = EngineRequestEnvelope(requestID: requestID, method: method, params: params)
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let payload = try encoder.encode(envelope)
        guard payload.count + 1 <= Self.maximumFrameBytes else { throw EngineProtocolError.frameTooLarge }

        var streamContinuation: AsyncThrowingStream<EngineResponse, Error>.Continuation!
        let stream = AsyncThrowingStream<EngineResponse, Error>(bufferingPolicy: .bufferingNewest(Self.maximumBufferedResponses)) { continuation in
            streamContinuation = continuation
            continuation.onTermination = { [weak self] _ in
                Task { await self?.consumerStopped(requestID: requestID) }
            }
        }
        pending[requestID] = PendingRequest(continuation: streamContinuation, lastSequence: nil, timeoutTask: nil)

        var line = payload
        line.append(0x0A)
        do {
            try stdin?.write(contentsOf: line)
        } catch {
            finishRequest(requestID, error: EngineProtocolError.processUnavailable(error.localizedDescription))
            throw EngineProtocolError.processUnavailable(error.localizedDescription)
        }
        let timeoutNanoseconds = UInt64(min(requestTimeoutSeconds, 86_400) * 1_000_000_000)
        let timeoutTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: timeoutNanoseconds)
            guard !Task.isCancelled else { return }
            await self?.requestTimedOut(requestID, launchID: launchID)
        }
        pending[requestID]?.timeoutTask = timeoutTask
        return EngineRequest(requestID: requestID, events: stream)
    }

    public func cancel(jobID: String? = nil, requestID: String? = nil) async throws {
        var params: [String: JSONValue] = [:]
        if let jobID { params["job_id"] = .string(jobID) }
        if let requestID { params["request_id"] = .string(requestID) }
        guard jobID != nil || requestID != nil else { throw EngineProtocolError.invalidState("A job ID or request ID is required to cancel.") }
        try sendUnobservedRequest("cancel", params: params)
    }

    public func shutdown(gracefulTimeout: TimeInterval = 10) async {
        guard !stopped else { return }
        if process?.isRunning == true, let request = try? await self.request("shutdown", params: [:]) {
            let timeoutNanoseconds = UInt64(max(0.01, min(gracefulTimeout, 300)) * 1_000_000_000)
            await withTaskGroup(of: Void.self) { group in
                group.addTask {
                    do {
                        for try await response in request.events where response.isTerminal { break }
                    } catch {
                        // The process is still stopped below if the acknowledgement is lost.
                    }
                }
                group.addTask {
                    try? await Task.sleep(nanoseconds: timeoutNanoseconds)
                }
                await group.next()
                group.cancelAll()
            }
        }
        stopped = true
        failAllPending(EngineProtocolError.processUnavailable("The engine client shut down."))
        stdin?.closeFile()
        process?.terminate()
        outputContinuation?.finish()
        removePipeHandlers()
    }

    private func startIfNeeded() throws {
        if let process {
            if process.isRunning { return }
            throw EngineProtocolError.processUnavailable("The previous engine process is still closing.")
        }
        guard FileManager.default.isExecutableFile(atPath: executableURL.path) else {
            throw EngineProtocolError.missingExecutable(executableURL)
        }

        let child = Process()
        let launchID = UUID()
        let inputPipe = Pipe()
        let outputPipe = Pipe()
        let errorPipe = Pipe()
        child.executableURL = executableURL
        let supportDirectory = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("Sorta", isDirectory: true).path
        let cacheDirectory = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first!
            .appendingPathComponent("Sorta", isDirectory: true).path
        let globalConfig = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent(".sorta/config", isDirectory: false).path
        child.arguments = launchArguments ?? ["--data-dir", supportDirectory, "--cache-dir", cacheDirectory, "--global-config", globalConfig]
        child.standardInput = inputPipe
        child.standardOutput = outputPipe
        child.standardError = errorPipe

        let (outputStream, continuation) = AsyncStream<Data>.makeStream(bufferingPolicy: .bufferingOldest(Self.maximumBufferedChunks))
        let outputHandle = outputPipe.fileHandleForReading
        let errorHandle = errorPipe.fileHandleForReading
        let outputQueue = DispatchQueue(label: "com.sorta.engine.stdout.\(launchID.uuidString)")
        outputContinuation = continuation
        stdin = inputPipe.fileHandleForWriting
        stdout = outputHandle
        stderr = errorHandle
        process = child
        processGeneration = launchID
        partialFrame.removeAll(keepingCapacity: true)
        stderrTail.removeAll(keepingCapacity: true)

        let client = self
        outputHandle.readabilityHandler = { handle in
            outputQueue.async {
                let data = handle.availableData
                if data.isEmpty { return }
                if case .dropped = continuation.yield(data) {
                    continuation.finish()
                    Task { await client.protocolFailure(EngineProtocolError.malformedFrame("stdout exceeded the bounded reader buffer"), launchID: launchID) }
                }
            }
        }
        errorHandle.readabilityHandler = { handle in
            let data = handle.availableData
            if !data.isEmpty { Task { await client.retainStderr(data, launchID: launchID) } }
        }
        child.terminationHandler = { terminated in
            outputQueue.async {
                outputHandle.readabilityHandler = nil
                while true {
                    let data = outputHandle.availableData
                    if data.isEmpty { break }
                    if case .dropped = continuation.yield(data) {
                        Task { await client.protocolFailure(EngineProtocolError.malformedFrame("stdout exceeded the bounded reader buffer"), launchID: launchID) }
                        break
                    }
                }
                continuation.finish()
                Task { await client.processDidTerminate(status: terminated.terminationStatus, launchID: launchID) }
            }
        }

        do {
            try child.run()
        } catch {
            removePipeHandlers()
            process = nil
            processGeneration = nil
            outputContinuation?.finish()
            outputContinuation = nil
            throw EngineProtocolError.processUnavailable(error.localizedDescription)
        }

        outputReader = Task { [weak self] in
            for await data in outputStream {
                await self?.receive(data, launchID: launchID)
            }
        }
    }

    private func receive(_ data: Data, launchID: UUID) {
        guard processGeneration == launchID else { return }
        var start = data.startIndex
        while start < data.endIndex {
            guard let newline = data[start...].firstIndex(of: 0x0A) else {
                partialFrame.append(data[start...])
                if partialFrame.count > Self.maximumFrameBytes {
                    protocolFailure(EngineProtocolError.frameTooLarge, launchID: launchID)
                }
                return
            }
            partialFrame.append(data[start..<newline])
            guard partialFrame.count <= Self.maximumFrameBytes else {
                protocolFailure(EngineProtocolError.frameTooLarge, launchID: launchID)
                return
            }
            if !partialFrame.isEmpty { decodeFrame(partialFrame, launchID: launchID) }
            partialFrame.removeAll(keepingCapacity: true)
            start = data.index(after: newline)
        }
    }

    private func decodeFrame(_ frame: Data, launchID: UUID) {
        do {
            let decoder = JSONDecoder()
            decoder.keyDecodingStrategy = .convertFromSnakeCase
            let response = try decoder.decode(EngineResponse.self, from: frame)
            let knownRequest = pending[response.requestID] != nil
            guard knownRequest || recentTerminalSet.contains(response.requestID) else { return }
            guard response.protocolVersion == 1 else {
                finishRequest(response.requestID, error: EngineProtocolError.unsupportedProtocol(response.protocolVersion))
                rememberTerminal(response.requestID)
                return
            }
            guard ["progress", "completed", "failed", "cancelled"].contains(response.event), response.seq > 0 else {
                protocolFailure(EngineProtocolError.malformedFrame("unknown event or non-positive sequence number"), launchID: launchID)
                return
            }
            guard var request = pending[response.requestID] else {
                protocolFailure(EngineProtocolError.malformedFrame("received an event after the terminal response"), launchID: launchID)
                return
            }
            if let last = request.lastSequence, response.seq <= last {
                protocolFailure(EngineProtocolError.malformedFrame("response sequence numbers did not increase"), launchID: launchID)
                return
            }
            request.lastSequence = response.seq
            pending[response.requestID] = request
            request.continuation.yield(redacted(response))
            if response.isTerminal {
                rememberTerminal(response.requestID)
                finishRequest(response.requestID)
            }
        } catch {
            protocolFailure(EngineProtocolError.malformedFrame(error.localizedDescription), launchID: launchID)
        }
    }

    private func protocolFailure(_ error: Error, launchID: UUID) {
        guard processGeneration == launchID else { return }
        failAllPending(error)
        process?.terminate()
    }

    /// Process termination can race pipe readability. Finish the byte stream only after
    /// draining the closed pipe, then let the serial reader route every final frame.
    private func processDidTerminate(status: Int32, launchID: UUID) async {
        guard processGeneration == launchID else { return }
        outputContinuation?.finish()
        if let outputReader { await outputReader.value }
        guard processGeneration == launchID else { return }
        removePipeHandlers()
        if !partialFrame.isEmpty {
            failAllPending(EngineProtocolError.malformedFrame("stdout ended with an unterminated frame"))
        }
        if !pending.isEmpty { failAllPending(EngineProtocolError.helperExited("exit status \(status)")) }
        stdin?.closeFile()
        process = nil
        processGeneration = nil
        stdin = nil
        stdout = nil
        stderr = nil
        outputContinuation = nil
        outputReader = nil
    }

    private func retainStderr(_ data: Data, launchID: UUID) {
        guard processGeneration == launchID else { return }
        stderrTail.append(data)
        if stderrTail.count > Self.maximumStderrBytes {
            stderrTail.removeFirst(stderrTail.count - Self.maximumStderrBytes)
        }
    }

    private func registerSecrets(in params: [String: JSONValue]) throws {
        for (key, value) in params {
            guard Self.sensitiveParameterNames.contains(key.lowercased()), case .string(let secret) = value else { continue }
            guard secret.utf8.count <= 4096 else {
                throw EngineProtocolError.invalidState("Credential fields must be 4 KiB or smaller.")
            }
            guard !secret.isEmpty, !knownSecrets.contains(secret) else { continue }
            guard knownSecrets.count < 32 else {
                throw EngineProtocolError.invalidState("Restart Sorta before using more than 32 provider credentials in one session.")
            }
            knownSecrets.append(secret)
        }
    }

    private func redact(_ string: String) -> String {
        knownSecrets.sorted { $0.count > $1.count }.reduce(string) { value, secret in
            value.replacingOccurrences(of: secret, with: "[redacted]")
        }
    }

    private func redacted(_ value: JSONValue) -> JSONValue {
        switch value {
        case .string(let string): .string(redact(string))
        case .array(let items): .array(items.map(redacted))
        case .object(let object): .object(object.mapValues(redacted))
        default: value
        }
    }

    private func redacted(_ response: EngineResponse) -> EngineResponse {
        let error = response.error.map {
            EngineErrorInfo(code: $0.code, message: redact($0.message), operationID: $0.operationID,
                            recoveryAction: $0.recoveryAction, details: $0.details.map(redacted))
        }
        return EngineResponse(protocolVersion: response.protocolVersion, requestID: response.requestID,
                              jobID: response.jobID, seq: response.seq, event: response.event,
                              stage: response.stage, completed: response.completed, total: response.total,
                              filesSeen: response.filesSeen, message: response.message.map(redact),
                              result: response.result.map(redacted), error: error)
    }

    private func failAllPending(_ error: Error) {
        let requests = pending.values
        pending.removeAll()
        for request in requests {
            request.timeoutTask?.cancel()
            request.continuation.finish(throwing: error)
        }
    }

    private func finishRequest(_ requestID: String, error: Error) {
        guard let request = pending.removeValue(forKey: requestID) else { return }
        request.timeoutTask?.cancel()
        request.continuation.finish(throwing: error)
    }

    private func finishRequest(_ requestID: String) {
        guard let request = pending.removeValue(forKey: requestID) else { return }
        request.timeoutTask?.cancel()
        request.continuation.finish()
    }

    private func requestTimedOut(_ requestID: String, launchID: UUID) {
        guard processGeneration == launchID else { return }
        finishRequest(requestID, error: EngineProtocolError.responseTimedOut)
        sendUnobservedCancellation(for: requestID)
    }

    private func sendUnobservedCancellation(for requestID: String) {
        try? sendUnobservedRequest("cancel", params: ["request_id": .string(requestID)])
    }

    private func sendUnobservedRequest(_ method: String, params: [String: JSONValue]) throws {
        guard process?.isRunning == true else { throw EngineProtocolError.processUnavailable("The engine process is not running.") }
        let envelope = EngineRequestEnvelope(requestID: UUID().uuidString.lowercased(), method: method, params: params)
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let payload = try encoder.encode(envelope)
        guard payload.count + 1 <= Self.maximumFrameBytes else { throw EngineProtocolError.frameTooLarge }
        var line = payload
        line.append(0x0A)
        try stdin?.write(contentsOf: line)
    }

    private func rememberTerminal(_ requestID: String) {
        guard recentTerminalSet.insert(requestID).inserted else { return }
        recentTerminalIDs.append(requestID)
        if recentTerminalIDs.count > Self.maximumRecentTerminalIDs {
            recentTerminalSet.remove(recentTerminalIDs.removeFirst())
        }
    }

    private func consumerStopped(requestID: String) {
        // If a consumer abandons an unfinished stream, cancel its helper job at a safe point.
        if let request = pending.removeValue(forKey: requestID) {
            request.timeoutTask?.cancel()
            sendUnobservedCancellation(for: requestID)
        }
    }

    private func removePipeHandlers() {
        stdout?.readabilityHandler = nil
        stderr?.readabilityHandler = nil
    }
}
