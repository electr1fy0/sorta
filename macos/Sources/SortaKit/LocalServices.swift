import Foundation
import Combine
import Security

public struct SavedFolder: Identifiable, Codable, Equatable, Sendable {
    public let id: UUID
    public let name: String
    public let bookmark: Data

    public init(id: UUID = UUID(), name: String, bookmark: Data) {
        self.id = id
        self.name = name
        self.bookmark = bookmark
    }
}

@MainActor
public final class FolderBookmarkStore: ObservableObject {
    @Published public private(set) var folders: [SavedFolder] = []
    private let defaults: UserDefaults
    private let storageKey = "com.sorta.savedFolders.v1"

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        if let data = defaults.data(forKey: storageKey),
           let decoded = try? JSONDecoder().decode([SavedFolder].self, from: data) {
            folders = decoded
        }
    }

    public func add(_ url: URL) throws {
        let standardized = url.standardizedFileURL
        if folders.contains(where: { resolve($0)?.standardizedFileURL == standardized }) { return }
        let data = try standardized.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil)
        folders.append(SavedFolder(name: standardized.lastPathComponent.isEmpty ? standardized.path : standardized.lastPathComponent, bookmark: data))
        persist()
    }

    public func resolve(_ folder: SavedFolder) -> URL? {
        var stale = false
        guard let url = try? URL(resolvingBookmarkData: folder.bookmark, options: [], relativeTo: nil, bookmarkDataIsStale: &stale) else { return nil }
        if stale, let refreshed = try? url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil),
           let index = folders.firstIndex(where: { $0.id == folder.id }) {
            folders[index] = SavedFolder(id: folder.id, name: folder.name, bookmark: refreshed)
            persist()
        }
        return url
    }

    public func remove(_ folder: SavedFolder) {
        folders.removeAll { $0.id == folder.id }
        persist()
    }

    private func persist() {
        guard let data = try? JSONEncoder().encode(folders) else { return }
        defaults.set(data, forKey: storageKey)
    }
}

public protocol CredentialStore: Sendable {
    func read() async throws -> String?
    func write(_ value: String) async throws
    func delete() async throws
}

public actor KeychainCredentialStore: CredentialStore {
    private let service: String
    private let account: String

    public init(service: String = "com.sorta.desktop", account: String = "model-api-key") {
        self.service = service
        self.account = account
    }

    public func read() throws -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else { throw KeychainError(status) }
        return String(data: data, encoding: .utf8)
    }

    public func write(_ value: String) throws {
        let data = Data(value.utf8)
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        let update: [String: Any] = [kSecValueData as String: data]
        let status = SecItemUpdate(query as CFDictionary, update as CFDictionary)
        if status == errSecItemNotFound {
            var add = query
            add[kSecValueData as String] = data
            let addStatus = SecItemAdd(add as CFDictionary, nil)
            guard addStatus == errSecSuccess else { throw KeychainError(addStatus) }
        } else if status != errSecSuccess {
            throw KeychainError(status)
        }
    }

    public func delete() throws {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        let status = SecItemDelete(query as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else { throw KeychainError(status) }
    }
}

public struct KeychainError: Error, LocalizedError, Equatable {
    public let status: OSStatus
    public init(_ status: OSStatus) { self.status = status }
    public var errorDescription: String? { "Could not access the Sorta API credential in Keychain (status \(status))." }
}

public enum SortMode: String, CaseIterable, Identifiable, Sendable {
    case rules
    case rename
    case duplicates
    case goal
    case aiRename = "ai_rename"

    public var id: String { rawValue }
    public var title: String {
        switch self {
        case .rules: "Organize"
        case .rename: "Rename"
        case .duplicates: "Duplicates"
        case .goal: "AI goal"
        case .aiRename: "AI rename"
        }
    }
    public var symbol: String {
        switch self {
        case .rules: "folder.badge.gearshape"
        case .rename: "textformat"
        case .duplicates: "doc.on.doc"
        case .goal: "sparkles"
        case .aiRename: "wand.and.stars"
        }
    }
    public var usesAI: Bool { self == .goal || self == .aiRename }
}

public enum WorkspacePage: String, Identifiable, Sendable {
    case workspace
    case rules
    case history
    case settings
    public var id: String { rawValue }
}

public enum WorkspaceState: Equatable, Sendable {
    case disconnected
    case ready
    case analyzing
    case reviewing
    case validating
    case applying
    case rollingBack
    case completed
    case failed(String)
    case recoveryRequired(String)
    case needsClarification

    public var isBusy: Bool {
        switch self {
        case .analyzing, .validating, .applying, .rollingBack: true
        default: false
        }
    }
}

public enum RenameCase: String, CaseIterable, Identifiable, Sendable {
    case lower
    case upper
    case title
    case snake
    case kebab
    case camel
    case pascal
    public var id: String { rawValue }
    public var displayName: String { rawValue.capitalized }
}

public enum AppStorageSettings {
    public static let modelKey = "com.sorta.model.v1"
    public static let baseURLKey = "com.sorta.baseURL.v1"
    public static let operationPageSize = 200
}
