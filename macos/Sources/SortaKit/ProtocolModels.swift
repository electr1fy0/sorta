import Foundation

public enum JSONValue: Codable, Equatable, Sendable {
    case object([String: JSONValue])
    case array([JSONValue])
    case string(String)
    case integer(Int64)
    case unsigned(UInt64)
    case number(Double)
    case bool(Bool)
    case null

    public init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()
        if container.decodeNil() { self = .null }
        else if let value = try? container.decode(Bool.self) { self = .bool(value) }
        else if let value = try? container.decode(Int64.self) { self = .integer(value) }
        else if let value = try? container.decode(UInt64.self) { self = .unsigned(value) }
        else if let value = try? container.decode(Double.self) { self = .number(value) }
        else if let value = try? container.decode(String.self) { self = .string(value) }
        else if let value = try? container.decode([String: JSONValue].self) { self = .object(value) }
        else if let value = try? container.decode([JSONValue].self) { self = .array(value) }
        else { throw DecodingError.dataCorruptedError(in: container, debugDescription: "Unsupported JSON value") }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .object(let value): try container.encode(value)
        case .array(let value): try container.encode(value)
        case .string(let value): try container.encode(value)
        case .integer(let value): try container.encode(value)
        case .unsigned(let value): try container.encode(value)
        case .number(let value): try container.encode(value)
        case .bool(let value): try container.encode(value)
        case .null: try container.encodeNil()
        }
    }

    public var stringValue: String? { if case .string(let value) = self { value } else { nil } }
    public var objectValue: [String: JSONValue]? { if case .object(let value) = self { value } else { nil } }
    public var arrayValue: [JSONValue]? { if case .array(let value) = self { value } else { nil } }
    public var intValue: Int? {
        switch self {
        case .integer(let value): Int(exactly: value)
        case .unsigned(let value): Int(exactly: value)
        case .number(let value) where value.isFinite: Int(exactly: value)
        default: nil
        }
    }
}

public struct EngineRequestEnvelope: Codable, Sendable {
    public var protocolVersion: Int = 1
    public let requestID: String
    public let method: String
    public let params: [String: JSONValue]

    public init(requestID: String, method: String, params: [String: JSONValue]) {
        self.requestID = requestID
        self.method = method
        self.params = params
    }

    enum CodingKeys: String, CodingKey {
        case protocolVersion
        case requestID = "requestId"
        case method
        case params
    }
}

public struct EngineErrorInfo: Codable, Equatable, Sendable {
    public let code: String
    public let message: String
    public let operationID: String?
    public let recoveryAction: String?
    public let details: JSONValue?

    public init(code: String, message: String, operationID: String? = nil, recoveryAction: String? = nil, details: JSONValue? = nil) {
        self.code = code
        self.message = message
        self.operationID = operationID
        self.recoveryAction = recoveryAction
        self.details = details
    }

    enum CodingKeys: String, CodingKey {
        case code, message
        case operationID = "operationId"
        case recoveryAction
        case details
    }
}

public struct EngineResponse: Codable, Equatable, Sendable {
    public let protocolVersion: Int
    public let requestID: String
    public let jobID: String?
    public let seq: Int
    public let event: String
    public let stage: String?
    public let completed: Int?
    public let total: Int?
    public let filesSeen: Int?
    public let message: String?
    public let result: JSONValue?
    public let error: EngineErrorInfo?

    public init(
        protocolVersion: Int,
        requestID: String,
        jobID: String? = nil,
        seq: Int,
        event: String,
        stage: String? = nil,
        completed: Int? = nil,
        total: Int? = nil,
        filesSeen: Int? = nil,
        message: String? = nil,
        result: JSONValue? = nil,
        error: EngineErrorInfo? = nil
    ) {
        self.protocolVersion = protocolVersion
        self.requestID = requestID
        self.jobID = jobID
        self.seq = seq
        self.event = event
        self.stage = stage
        self.completed = completed
        self.total = total
        self.filesSeen = filesSeen
        self.message = message
        self.result = result
        self.error = error
    }

    public var isTerminal: Bool { ["completed", "failed", "cancelled"].contains(event) }

    enum CodingKeys: String, CodingKey {
        case protocolVersion
        case requestID = "requestId"
        case jobID = "jobId"
        case seq, event, stage, completed, total, filesSeen, message, result, error
    }

    public func decodeResult<T: Decodable>(_ type: T.Type) throws -> T {
        guard let result else { throw EngineProtocolError.missingResult }
        let data = try JSONEncoder.protocolEncoder.encode(result)
        return try JSONDecoder.protocolDecoder.decode(type, from: data)
    }
}

public struct EngineRequest: Sendable {
    public let requestID: String
    public let events: AsyncThrowingStream<EngineResponse, Error>
    public init(requestID: String, events: AsyncThrowingStream<EngineResponse, Error>) {
        self.requestID = requestID
        self.events = events
    }
}

public protocol EngineTransport: Sendable {
    func request(_ method: String, params: [String: JSONValue]) async throws -> EngineRequest
}

public enum EngineProtocolError: Error, LocalizedError, Equatable {
    case frameTooLarge
    case malformedFrame(String)
    case unsupportedProtocol(Int)
    case missingResult
    case missingExecutable(URL)
    case processUnavailable(String)
    case helperExited(String)
    case requestFailed(String, String)
    case invalidState(String)
    case responseTimedOut

    public var errorDescription: String? {
        switch self {
        case .frameTooLarge: "The engine sent a message larger than the 1 MiB protocol limit."
        case .malformedFrame(let message): "The engine sent an invalid protocol message: \(message)"
        case .unsupportedProtocol(let version): "The engine protocol version \(version) is not supported."
        case .missingResult: "The engine completed without a result."
        case .missingExecutable(let url): "The bundled engine could not be found at \(url.path)."
        case .processUnavailable(let message): "The engine could not start: \(message)"
        case .helperExited(let message): "The engine stopped unexpectedly. \(message)"
        case .requestFailed(let code, let message): "\(message) (\(code))"
        case .invalidState(let message): message
        case .responseTimedOut: "The engine did not respond in time."
        }
    }
}

public struct RootFingerprint: Codable, Equatable, Sendable {
    public let device: UInt64?
    public let inode: UInt64?
    public let size: Int64?
    public let modTime: Int64?
    public let sha256: String?
}

public struct Operation: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public let kind: String
    public let source: String
    public let destination: String
    public let size: Int64
    public let fingerprint: JSONValue?
    public let reason: String
    public let groupID: String?
    public let dependsOn: [String]?

    public var displayAction: String {
        switch kind {
        case "move": "Move"
        case "rename": "Rename"
        case "dedupe": "Hold duplicate"
        case "mkdir": "Create folder"
        case "rmdir": "Remove folder"
        default: kind.capitalized
        }
    }

    public var displaySize: String { ByteCountFormatter.string(fromByteCount: size, countStyle: .file) }

    public init(id: String, kind: String, source: String = "", destination: String = "", size: Int64 = 0,
                fingerprint: JSONValue? = nil, reason: String = "", groupID: String? = nil, dependsOn: [String]? = nil) {
        self.id = id
        self.kind = kind
        self.source = source
        self.destination = destination
        self.size = size
        self.fingerprint = fingerprint
        self.reason = reason
        self.groupID = groupID
        self.dependsOn = dependsOn
    }

    enum CodingKeys: String, CodingKey {
        case id, kind, source, destination, size, fingerprint, reason
        case groupID = "groupId"
        case dependsOn
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(String.self, forKey: .id)
        kind = try container.decode(String.self, forKey: .kind)
        source = try container.decodeIfPresent(String.self, forKey: .source) ?? ""
        destination = try container.decodeIfPresent(String.self, forKey: .destination) ?? ""
        size = try container.decodeIfPresent(Int64.self, forKey: .size) ?? 0
        fingerprint = try container.decodeIfPresent(JSONValue.self, forKey: .fingerprint)
        reason = try container.decodeIfPresent(String.self, forKey: .reason) ?? ""
        groupID = try container.decodeIfPresent(String.self, forKey: .groupID)
        dependsOn = try container.decodeIfPresent([String].self, forKey: .dependsOn)
    }
}

public struct DuplicateGroup: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public let keeper: String
    public let members: [String]
    public let memberCount: Int?
    public let size: Int64

    public init(id: String, keeper: String, members: [String], size: Int64, memberCount: Int? = nil) {
        self.id = id
        self.keeper = keeper
        self.members = members
        self.size = size
        self.memberCount = memberCount
    }

    enum CodingKeys: String, CodingKey { case id, keeper, members, memberCount, size }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(String.self, forKey: .id)
        keeper = try container.decode(String.self, forKey: .keeper)
        members = try container.decodeIfPresent([String].self, forKey: .members) ?? []
        memberCount = try container.decodeIfPresent(Int.self, forKey: .memberCount)
        size = try container.decodeIfPresent(Int64.self, forKey: .size) ?? 0
    }
}

public struct DuplicateGroupsPage: Codable, Equatable, Sendable {
    public let groups: [DuplicateGroup]
    public let nextCursor: Int?
    public let total: Int?
}

public struct DuplicateMembersPage: Codable, Equatable, Sendable {
    public let members: [String]
    public let keeper: String
    public let nextCursor: Int?
    public let total: Int?
}

public struct DuplicateMemberViewPage: Equatable, Sendable {
    public let members: [String]
    public let cursor: Int
    public let total: Int
    public let nextCursor: Int?
    public let canGoBack: Bool

    public init(members: [String], cursor: Int, total: Int, nextCursor: Int?, canGoBack: Bool) {
        self.members = members
        self.cursor = cursor
        self.total = total
        self.nextCursor = nextCursor
        self.canGoBack = canGoBack
    }
}

public struct OperationSummary: Codable, Equatable, Sendable {
    public let operationCount: Int?
    public let filesScanned: Int?
    public let bytesMoved: Int64?
    public let bytesHeld: Int64?
    public let message: String?
}

public struct Plan: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public let root: String
    public let mode: String
    public let rootFingerprint: RootFingerprint?
    public let createdAt: String?
    public let operations: [Operation]?
    public let warnings: [String]?
    public let duplicateGroups: [DuplicateGroup]?
    public let summary: String?
    public let operationCount: Int?
    public let totalBytes: Int64?
    public let duplicateGroupCount: Int?
    public let nextCursor: Int?
    public let continuationID: String?
    public let questions: [String]?
    public let undoOf: String?

    enum CodingKeys: String, CodingKey {
        case id, root, mode, rootFingerprint, createdAt, operations, warnings, duplicateGroups, summary
        case operationCount, totalBytes, duplicateGroupCount, nextCursor
        case continuationID = "continuationId"
        case questions, undoOf
    }
}

public struct OperationPage: Codable, Equatable, Sendable {
    public let operations: [Operation]
    public let nextCursor: Int?
    public let total: Int?
}

public struct Selection: Codable, Sendable {
    public let include: [String]
    public init(include: [String]) { self.include = include }
}

public struct SelectionValidation: Codable, Equatable, Sendable {
    public let operations: [Operation]?
    public let conflicts: [JSONValue]?
    public let warnings: [String]?
    public let valid: Bool?
}

public struct TransactionRecord: Codable, Identifiable, Equatable, Sendable {
    public let id: String
    public let root: String
    public let status: String
    public let createdAt: String?
    public let operations: [Operation]?
    public let operationCount: Int?
    public let undoOf: String?
    public let requestKey: String?
    public let warnings: [String]?
    public let canUndoFlag: Bool?
    public let isUndone: Bool?

    public var canUndo: Bool { canUndoFlag ?? (["committed", "committed_with_warning", "committed_with_cleanup_warning"].contains(status) && undoOf == nil && isUndone != true) }
    public var displayStatus: String { isUndone == true ? "Undone" : status.replacingOccurrences(of: "_", with: " ").capitalized }

    enum CodingKeys: String, CodingKey {
        case id, root, status, createdAt, operations, operationCount, undoOf, requestKey, warnings, isUndone
        case canUndoFlag = "canUndo"
    }
}

public struct TransactionList: Codable, Equatable, Sendable {
    public let transactions: [TransactionRecord]
    public let nextCursor: Int?
    public let total: Int?
}

public struct ConfigDocument: Codable, Equatable, Sendable {
    public let text: String
    public let revision: String
    public let path: String?
    public let source: String?
    public let valid: Bool?
    public let errors: [String]?
    public let warnings: [String]?
}

public struct EngineHello: Codable, Equatable, Sendable {
    public let protocolVersion: Int
    public let engineVersion: String
    public let capabilities: [String]
}

public struct ProgressSnapshot: Equatable, Sendable {
    public let stage: String
    public let completed: Int?
    public let total: Int?
    public let filesSeen: Int?
    public let message: String?
    public var fraction: Double? {
        guard let completed, let total, total > 0 else { return nil }
        return min(1, max(0, Double(completed) / Double(total)))
    }

    public init(stage: String, completed: Int? = nil, total: Int? = nil, filesSeen: Int? = nil, message: String? = nil) {
        self.stage = stage
        self.completed = completed
        self.total = total
        self.filesSeen = filesSeen
        self.message = message
    }
}

extension JSONEncoder {
    fileprivate static var protocolEncoder: JSONEncoder {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        return encoder
    }
}

extension JSONDecoder {
    fileprivate static var protocolDecoder: JSONDecoder {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return decoder
    }
}

public extension Dictionary where Key == String, Value == JSONValue {
    static func json(_ pairs: (String, JSONValue)...) -> [String: JSONValue] { Dictionary(uniqueKeysWithValues: pairs) }
}

public extension JSONValue {
    static func int(_ value: Int) -> JSONValue { .integer(Int64(value)) }
    static func string(_ value: String?) -> JSONValue { value.map(JSONValue.string) ?? .null }
    static func strings(_ values: [String]) -> JSONValue { .array(values.map(JSONValue.string)) }
}
