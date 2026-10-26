import Foundation
import SortaKit
import Testing
import Darwin

@Suite
struct EngineProtocolTests {
    private struct Answer: Decodable, Equatable { let ok: Bool }
    private enum ExpectedFailure { case malformedFrame, oversizedFrame }

    @Test func decodesSnakeCasePlanAndOptionalClarificationFields() throws {
        let json = #"{"id":"p-1","root":"/tmp/test","mode":"goal","operation_count":7,"next_cursor":100,"continuation_id":"c-2","questions":["Which year?"],"operations":[],"warnings":[],"duplicate_groups":[],"summary":"Choose a date"}"#
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let plan = try decoder.decode(Plan.self, from: Data(json.utf8))
        #expect(plan.operationCount == 7)
        #expect(plan.nextCursor == 100)
        #expect(plan.continuationID == "c-2")
        #expect(plan.questions == ["Which year?"])
        #expect(plan.summary == "Choose a date")
    }

    @Test func decodesSharedGoFixturesWithoutLosingNanosecondPrecision() throws {
        let fixtureURL = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .appendingPathComponent("../../../protocol/v1/fixtures.json")
            .standardizedFileURL
        let fixtureData = try Data(contentsOf: fixtureURL)
        let fixture = try JSONDecoder().decode([String: JSONValue].self, from: fixtureData)
        let encoder = JSONEncoder()
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase

        func response(_ key: String) throws -> EngineResponse {
            guard let value = fixture[key] else { throw EngineProtocolError.missingResult }
            return try decoder.decode(EngineResponse.self, from: encoder.encode(value))
        }

        let hello = try response("hello_response")
        #expect(try hello.decodeResult(EngineHello.self).engineVersion == "fixture")
        let plan = try response("plan_response").decodeResult(Plan.self)
        #expect(plan.operationCount == 2)
        #expect(plan.nextCursor == 2)
        #expect(plan.rootFingerprint?.modTime == 1_793_016_000_123_456_789)
        #expect(plan.operations?.first?.source == "")
        #expect(plan.operations?.first?.size == 0)
        #expect(plan.operations?.first?.destination == "Documents")
        #expect(plan.operations?.last?.dependsOn == ["folder"])
        let failure = try response("failure_response")
        #expect(failure.error?.operationID == "move")
        #expect(failure.error?.recoveryAction == "analyze_again")
        let transaction = try response("transaction_response").decodeResult(TransactionRecord.self)
        #expect(transaction.requestKey == "request-one")

        let request = EngineRequestEnvelope(requestID: "fixture-request", method: "plan", params: ["api_key": .string("test-key"), "idempotency_key": .string("stable-key")])
        let requestEncoder = JSONEncoder()
        requestEncoder.keyEncodingStrategy = .convertToSnakeCase
        let requestText = String(decoding: try requestEncoder.encode(request), as: UTF8.self)
        #expect(requestText.contains("\"request_id\""))
        #expect(requestText.contains("\"api_key\""))
        #expect(requestText.contains("\"idempotency_key\""))
    }

    @Test func realHelperPlansAppliesAndBuildsUndoPlanWhenConfigured() async throws {
        guard let helperPath = ProcessInfo.processInfo.environment["SORTA_TEST_ENGINE"], !helperPath.isEmpty else {
            // CI and local integration runs set SORTA_TEST_ENGINE to a freshly built helper.
            return
        }
        let scratch = FileManager.default.temporaryDirectory.appendingPathComponent("sorta-real-engine-\(UUID().uuidString)", isDirectory: true)
        let root = scratch.appendingPathComponent("fixture", isDirectory: true)
        let data = scratch.appendingPathComponent("data", isDirectory: true)
        let cache = scratch.appendingPathComponent("cache", isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: data, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: cache, withIntermediateDirectories: true)
        let original = root.appendingPathComponent("BUDGET_Report.TXT")
        try Data("reversible fixture".utf8).write(to: original)
        defer { try? FileManager.default.removeItem(at: scratch) }

        let client = EngineClient(
            executableURL: URL(fileURLWithPath: helperPath),
            launchArguments: ["--data-dir", data.path, "--cache-dir", cache.path, "--global-config", scratch.appendingPathComponent("missing-config").path],
            requestTimeoutSeconds: 60
        )
        defer { Task { await client.shutdown(gracefulTimeout: 1) } }

        let hello: EngineHello = try await requestValue(client, "hello", [:])
        #expect(hello.protocolVersion == 1)
        #expect(hello.capabilities.contains("undo"))

        let plan: Plan = try await requestValue(client, "plan", [
            "root": .string(root.path), "mode": .string("rename"), "case": .string("snake"),
        ])
        #expect(plan.mode == "rename")
        #expect(plan.operationCount == 1)
        let operations: OperationPage = try await requestValue(client, "operations", [
            "plan_id": .string(plan.id), "cursor": .int(0), "limit": .int(100),
        ])
        let planned = try #require(operations.operations.first)
        #expect(planned.source == "BUDGET_Report.TXT")
        #expect(planned.destination == "budget_report.TXT")

        let selection: JSONValue = .object(["include": .strings([planned.id])])
        let validation: SelectionValidation = try await requestValue(client, "validate", [
            "plan_id": .string(plan.id), "selection": selection,
        ])
        #expect(validation.valid == true)

        let transaction: TransactionRecord = try await requestValue(client, "apply", [
            "plan_id": .string(plan.id), "selection": selection,
            "idempotency_key": .string(UUID().uuidString.lowercased()),
        ])
        #expect(transaction.status == "committed")
        let renamed = root.appendingPathComponent("budget_report.TXT")
        #expect(FileManager.default.fileExists(atPath: renamed.path))

        let history: TransactionList = try await requestValue(client, "history", [
            "root": .string(root.path), "cursor": .int(0), "limit": .int(25),
        ])
        #expect(history.transactions.first?.id == transaction.id)
        let undoPlan: Plan = try await requestValue(client, "undo_plan", [
            "root": .string(root.path), "transaction_id": .string(transaction.id),
        ])
        #expect(undoPlan.undoOf == transaction.id)
        #expect((undoPlan.operationCount ?? 0) > 0)
        await client.shutdown(gracefulTimeout: 1)
    }

    @Test func consumesPartialFramesAndSeveralEventsForOneRequest() async throws {
        let script = #"""
        #!/bin/sh
        while IFS= read -r request; do
          request_id=$(printf '%s' "$request" | sed -E 's/.*"request_id":"([^"]+)".*/\1/')
          printf '{"protocol_version":1,"request_id":"%s","job_id":"j1","seq":1,"event":"progress","stage":"discovery",' "$request_id"
          sleep 0.02
          printf '"files_seen":3}\n{"protocol_version":1,"request_id":"%s","seq":2,"event":"completed","result":{"ok":true}}\n' "$request_id"
        done
        """#
        let client = try client(script: script)
        let request = try await client.request("fixture", params: [:])
        var events: [EngineResponse] = []
        for try await response in request.events { events.append(response) }
        #expect(events.map(\.event) == ["progress", "completed"])
        #expect(events.first?.filesSeen == 3)
        #expect(try events.last?.decodeResult(Answer.self) == Answer(ok: true))
        await client.shutdown()
    }

    @Test func ignoresUnknownRequestAndRejectsDuplicateSequenceNumbers() async throws {
        let script = #"""
        #!/bin/sh
        IFS= read -r request
        request_id=$(printf '%s' "$request" | sed -E 's/.*"request_id":"([^"]+)".*/\1/')
        printf '{"protocol_version":1,"request_id":"some-other-request","seq":1,"event":"completed","result":{}}\n'
        printf '{"protocol_version":1,"request_id":"%s","seq":1,"event":"progress","stage":"first"}\n' "$request_id"
        printf '{"protocol_version":1,"request_id":"%s","seq":1,"event":"progress","stage":"duplicate"}\n' "$request_id"
        printf '{"protocol_version":1,"request_id":"%s","seq":3,"event":"completed","result":{"ok":true}}\n' "$request_id"
        while IFS= read -r request; do
          request_id=$(printf '%s' "$request" | sed -E 's/.*"request_id":"([^"]+)".*/\1/')
          printf '{"protocol_version":1,"request_id":"%s","seq":1,"event":"completed","result":{}}\n' "$request_id"
        done
        """#
        let client = try client(script: script)
        let request = try await client.request("fixture", params: [:])
        var stages: [String] = []
        do {
            for try await response in request.events { if let stage = response.stage { stages.append(stage) } }
            Issue.record("Duplicate response sequence should fail the protocol")
        } catch let error as EngineProtocolError {
            if case .malformedFrame = error { } else { Issue.record("Unexpected error: \(error)") }
        }
        #expect(stages == ["first"])
        await client.shutdown()
    }

    @Test func rejectsUnsupportedProtocolVersion() async throws {
        let script = #"""
        #!/bin/sh
        IFS= read -r request
        request_id=$(printf '%s' "$request" | sed -E 's/.*"request_id":"([^"]+)".*/\1/')
        printf '{"protocol_version":99,"request_id":"%s","seq":1,"event":"completed","result":{}}\n' "$request_id"
        """#
        let client = try client(script: script)
        let request = try await client.request("fixture", params: [:])
        do {
            for try await _ in request.events {}
            Issue.record("Expected protocol version validation to fail")
        } catch let error as EngineProtocolError {
            #expect(error == .unsupportedProtocol(99))
        }
        await client.shutdown()
    }

    @Test func rejectsMalformedAndOversizedFrames() async throws {
        let malformed = #"""
        #!/bin/sh
        IFS= read -r request
        printf 'this is not JSON\n'
        """#
        try await assertRequestFails(script: malformed, expected: .malformedFrame)

        let oversized = #"""
        #!/bin/sh
        IFS= read -r request
        head -c 1048577 /dev/zero | tr '\000' x
        """#
        try await assertRequestFails(script: oversized, expected: .oversizedFrame)
    }

    @Test func rejectsUnknownEventsAndMissingSequenceNumbers() async throws {
        let unknownEvent = #"""
        #!/bin/sh
        IFS= read -r request
        request_id=$(printf '%s' "$request" | sed -E 's/.*"request_id":"([^"]+)".*/\1/')
        printf '{"protocol_version":1,"request_id":"%s","seq":1,"event":"surprise"}\n' "$request_id"
        """#
        try await assertRequestFails(script: unknownEvent, expected: .malformedFrame)

        let missingSequence = #"""
        #!/bin/sh
        IFS= read -r request
        request_id=$(printf '%s' "$request" | sed -E 's/.*"request_id":"([^"]+)".*/\1/')
        printf '{"protocol_version":1,"request_id":"%s","event":"completed","result":{}}\n' "$request_id"
        """#
        try await assertRequestFails(script: missingSequence, expected: .malformedFrame)
    }

    @Test func routesTerminalFrameBeforeImmediateHelperExit() async throws {
        let script = #"""
        #!/bin/sh
        IFS= read -r request
        request_id=$(printf '%s' "$request" | sed -E 's/.*"request_id":"([^"]+)".*/\1/')
        printf '{"protocol_version":1,"request_id":"%s","seq":1,"event":"completed","result":{"ok":true}}\n' "$request_id"
        exit 0
        """#
        let client = try client(script: script)
        let request = try await client.request("fixture", params: [:])
        var terminal: EngineResponse?
        for try await response in request.events { terminal = response }
        #expect(terminal?.event == "completed")
        #expect(try terminal?.decodeResult(Answer.self) == Answer(ok: true))
        await client.shutdown()
    }

    @Test func timesOutSilentHelperAndSendsSafeCancellation() async throws {
        let script = #"""
        #!/bin/sh
        IFS= read -r request
        IFS= read -r keepAlive
        """#
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("sorta-engine-timeout-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let executable = directory.appendingPathComponent("fake-engine")
        try script.write(to: executable, atomically: true, encoding: .utf8)
        guard chmod(executable.path, mode_t(S_IRUSR | S_IWUSR | S_IXUSR)) == 0 else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }
        let client = EngineClient(executableURL: executable, requestTimeoutSeconds: 0.05)
        let request = try await client.request("plan", params: [:])
        do {
            for try await _ in request.events {}
            Issue.record("Expected a silent helper to time out")
        } catch let error as EngineProtocolError {
            #expect(error == .responseTimedOut)
        }
        await client.shutdown(gracefulTimeout: 0.05)
    }

    @Test func boundsProgressBacklogButKeepsTerminalResponse() async throws {
        let script = #"""
        #!/bin/sh
        IFS= read -r request
        request_id=$(printf '%s' "$request" | sed -E 's/.*"request_id":"([^"]+)".*/\1/')
        i=1
        while [ "$i" -le 500 ]; do
          printf '{"protocol_version":1,"request_id":"%s","seq":%s,"event":"progress","stage":"scan"}\n' "$request_id" "$i"
          i=$((i + 1))
        done
        printf '{"protocol_version":1,"request_id":"%s","seq":501,"event":"completed","result":{"ok":true}}\n' "$request_id"
        """#
        let client = try client(script: script)
        let request = try await client.request("fixture", params: [:])
        var events: [EngineResponse] = []
        for try await response in request.events {
            events.append(response)
            try? await Task.sleep(nanoseconds: 1_000_000)
        }
        // A consumer can hold one response while stdout is flushing a bounded
        // chunk queue; the whole response backlog must still stay far below 501.
        #expect(events.count <= 128)
        #expect(events.last?.event == "completed")
        await client.shutdown()
    }

    @Test func reportsUnexpectedHelperExitWithoutUnboundedStderr() async throws {
        let script = #"""
        #!/bin/sh
        IFS= read -r request
        head -c 100000 /dev/zero | tr '\000' x >&2
        exit 37
        """#
        let client = try client(script: script)
        let request = try await client.request("fixture", params: [:])
        do {
            for try await _ in request.events {}
            Issue.record("Expected the helper exit to fail the request")
        } catch {
            #expect(error.localizedDescription.contains("exit status 37"))
            #expect(error.localizedDescription.utf8.count < 1024)
        }
        await client.shutdown()
    }

    @Test func redactsCredentialFromEngineErrorsAndRejectsOversizedSecret() async throws {
        let script = #"""
        #!/bin/sh
        IFS= read -r request
        request_id=$(printf '%s' "$request" | sed -E 's/.*"request_id":"([^"]+)".*/\1/')
        secret=$(printf '%s' "$request" | sed -E 's/.*"api_key":"([^"]+)".*/\1/')
        printf '{"protocol_version":1,"request_id":"%s","seq":1,"event":"failed","error":{"code":"provider_error","message":"provider echoed %s"}}\n' "$request_id" "$secret"
        """#
        let client = try client(script: script)
        let request = try await client.request("plan", params: ["api_key": .string("secret-token-123")])
        var message: String?
        for try await response in request.events { message = response.error?.message }
        #expect(message == "provider echoed [redacted]")
        do {
            _ = try await client.request("plan", params: ["api_key": .string(String(repeating: "x", count: 4097))])
            Issue.record("Expected oversized credentials to be rejected")
        } catch let error as EngineProtocolError {
            #expect(error.localizedDescription.contains("4 KiB"))
        }
        await client.shutdown()
    }

    @Test func cancellationUsesAnOrdinaryProtocolRequest() async throws {
        let script = #"""
        #!/bin/sh
        while IFS= read -r request; do
          request_id=$(printf '%s' "$request" | sed -E 's/.*"request_id":"([^"]+)".*/\1/')
          printf '{"protocol_version":1,"request_id":"%s","seq":1,"event":"completed","result":{"cancel_requested":true}}\n' "$request_id"
        done
        """#
        let client = try client(script: script)
        let probe = try await client.request("hello", params: [:])
        for try await _ in probe.events {}
        try await client.cancel(jobID: "job-7")
        await client.shutdown()
    }

    private func assertRequestFails(script: String, expected: ExpectedFailure) async throws {
        let client = try client(script: script)
        let request = try await client.request("fixture", params: [:])
        do {
            for try await _ in request.events {}
            Issue.record("Expected request to fail")
        } catch let error as EngineProtocolError {
            switch (expected, error) {
            case (.malformedFrame, .malformedFrame): break
            case (.oversizedFrame, .frameTooLarge): break
            default: Issue.record("Unexpected protocol error: \(error)")
            }
        }
        await client.shutdown()
    }

    private func requestValue<T: Decodable>(
        _ client: EngineClient,
        _ method: String,
        _ params: [String: JSONValue]
    ) async throws -> T {
        let request = try await client.request(method, params: params)
        for try await response in request.events {
            guard response.requestID == request.requestID else { continue }
            switch response.event {
            case "failed":
                throw EngineProtocolError.requestFailed(response.error?.code ?? "engine_error", response.error?.message ?? "Request failed")
            case "cancelled":
                throw EngineProtocolError.invalidState(response.message ?? "Request cancelled")
            case "completed":
                return try response.decodeResult(T.self)
            default:
                continue
            }
        }
        throw EngineProtocolError.helperExited("request ended without a terminal result")
    }

    private func client(script: String) throws -> EngineClient {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("sorta-engine-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let executable = directory.appendingPathComponent("fake-engine")
        try script.write(to: executable, atomically: true, encoding: .utf8)
        guard chmod(executable.path, mode_t(S_IRUSR | S_IWUSR | S_IXUSR)) == 0 else {
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
        }
        return EngineClient(executableURL: executable)
    }
}
