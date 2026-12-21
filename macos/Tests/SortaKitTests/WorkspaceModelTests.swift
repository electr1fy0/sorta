import Foundation
@testable import SortaKit
import Testing

private actor MemoryCredentials: CredentialStore {
    private var value: String?
    func read() -> String? { value }
    func write(_ value: String) { self.value = value }
    func delete() { value = nil }
}

private actor FixtureTransport: EngineTransport {
    private let planDelay: UInt64
    private let asksClarification: Bool
    private let clarificationQuestionCount: Int
    private let staleConfigRevision: Bool
    private let planOperationCount: Int?
    private let planTotalBytes: Int64?
    private let duplicateGroupCount: Int?
    private let duplicateMemberCount: Int?
    private let globalRulesPath: String
    private var ruleFiles: [String: ConfigDocument]?
    private var recorded: [(String, [String: JSONValue])] = []
    private var recoveryStatus: String?
    private let testOperation = SortaKit.Operation(id: "op-1", kind: "move", source: "notes.txt", destination: "Documents/notes.txt", size: 128, fingerprint: nil, reason: "Matched Documents rule", groupID: nil, dependsOn: nil)

    init(planDelay: UInt64 = 0, asksClarification: Bool = false, staleConfigRevision: Bool = false,
         planOperationCount: Int? = nil, planTotalBytes: Int64? = nil, clarificationQuestionCount: Int = 1,
         duplicateGroupCount: Int? = nil, duplicateMemberCount: Int? = nil,
         ruleFiles: [String: ConfigDocument]? = nil,
         globalRulesPath: String = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".sorta/config").path) {
        self.planDelay = planDelay
        self.asksClarification = asksClarification
        self.clarificationQuestionCount = clarificationQuestionCount
        self.staleConfigRevision = staleConfigRevision
        self.planOperationCount = planOperationCount
        self.planTotalBytes = planTotalBytes
        self.duplicateGroupCount = duplicateGroupCount
        self.duplicateMemberCount = duplicateMemberCount
        self.ruleFiles = ruleFiles
        self.globalRulesPath = globalRulesPath
    }

    func request(_ method: String, params: [String: JSONValue]) async throws -> EngineRequest {
        recorded.append((method, params))
        if method == "plan", planDelay > 0 { try await Task.sleep(nanoseconds: planDelay) }
        let requestID = UUID().uuidString
        var event = "completed"
        var error: EngineErrorInfo?
        let value: any Encodable
        switch method {
        case "hello":
            value = EngineHello(protocolVersion: 1, engineVersion: "test", capabilities: ["plan", "apply"])
        case "plan":
            let root = params["root"]?.stringValue ?? "/tmp"
            let continuation = params["continuation_id"]?.stringValue
            let questions = asksClarification && continuation == nil && params["mode"]?.stringValue == "goal"
                ? (0..<max(1, clarificationQuestionCount)).map { index in
                    index == 0 ? "Which year should Sorta use?" : "What category should I use (\(index + 1))?"
                }
                : []
            let count = questions.isEmpty ? (planOperationCount ?? 1) : 0
            let operations = questions.isEmpty ? (planOperationCount.map { count in
                (0..<min(count, 100)).map { index in
                    SortaKit.Operation(id: "op-\(index)", kind: "move", source: "item-\(index).txt", destination: "Sorted/item-\(index).txt", size: 128, fingerprint: nil, reason: "fixture", groupID: nil, dependsOn: nil)
                }
            } ?? [testOperation]) : []
            let groupCount = params["mode"]?.stringValue == "duplicates" ? (duplicateGroupCount ?? 0) : 0
            let groups = (0..<min(groupCount, 25)).map(makeDuplicateGroup)
            value = Plan(id: continuation == nil ? "plan-1" : "plan-2", root: root, mode: params["mode"]?.stringValue ?? "rules", rootFingerprint: nil, createdAt: "2026-10-26T00:00:00Z", operations: operations, warnings: [], duplicateGroups: groups, summary: questions.isEmpty ? nil : "Which year should Sorta use?", operationCount: count, totalBytes: questions.isEmpty ? (planTotalBytes ?? Int64(count) * 128) : 0, duplicateGroupCount: groupCount, nextCursor: count > operations.count ? operations.count : nil, continuationID: questions.isEmpty ? nil : "continuation-1", questions: questions, undoOf: nil)
        case "operations":
            value = OperationPage(operations: [testOperation], nextCursor: nil, total: 1)
        case "validate":
            value = SelectionValidation(operations: [testOperation], conflicts: [], warnings: [], valid: true)
        case "apply":
            value = TransactionRecord(id: "tx-1", root: params["root"]?.stringValue ?? "/tmp", status: "committed", createdAt: "2026-10-26T00:00:01Z", operations: [testOperation], operationCount: 1, undoOf: nil, requestKey: params["idempotency_key"]?.stringValue, warnings: [], canUndoFlag: nil, isUndone: nil)
        case "history":
            let cursor = params["cursor"]?.intValue ?? 0
            let record = TransactionRecord(id: "tx-\(cursor)", root: params["root"]?.stringValue ?? "/tmp", status: "committed", createdAt: "2026-10-26T00:00:00Z", operations: [], operationCount: 300, undoOf: nil, requestKey: nil, warnings: [], canUndoFlag: nil, isUndone: nil)
            value = TransactionList(transactions: [record], nextCursor: min(cursor + 25, 50), total: 50)
        case "transaction_operations":
            let cursor = params["cursor"]?.intValue ?? 0
            value = OperationPage(operations: [testOperation], nextCursor: cursor + 100 < 300 ? cursor + 100 : nil, total: 300)
        case "duplicate_groups":
            let cursor = params["cursor"]?.intValue ?? 0
            let end = min(duplicateGroupCount ?? 0, cursor + 25)
            let groups = cursor < end ? (cursor..<end).map(makeDuplicateGroup) : []
            value = DuplicateGroupsPage(groups: groups, nextCursor: end, total: duplicateGroupCount ?? 0)
        case "duplicate_members":
            let cursor = params["cursor"]?.intValue ?? 0
            let total = duplicateMemberCount ?? 2
            let end = min(total, cursor + 100)
            let groupID = params["group_id"]?.stringValue ?? "group-0"
            let members = cursor < end ? (cursor..<end).map { "\(groupID)/copy-\($0).txt" } : []
            value = DuplicateMembersPage(members: members, keeper: "\(groupID)/copy-0.txt", nextCursor: end, total: total)
        case "inspect", "recover":
            let records = recoveryStatus.map { status in
                [TransactionRecord(id: "recovery", root: "/tmp", status: status, createdAt: nil, operations: [], operationCount: 1, undoOf: nil, requestKey: nil, warnings: [], canUndoFlag: false, isUndone: nil)]
            } ?? []
            value = TransactionList(transactions: records, nextCursor: nil, total: records.count)
        case "default_config":
            value = ConfigDocument(text: "rules:\n  - folder: Defaults\n    catch_all: true\n",
                                   revision: "default-rev", path: "", source: nil, valid: true, errors: [], warnings: [])
        case "config":
            let root = URL(fileURLWithPath: params["root"]?.stringValue ?? "/tmp").resolvingSymlinksInPath()
            let project = root.appendingPathComponent(".sorta/config").path
            if ruleFiles == nil {
                ruleFiles = [project: ConfigDocument(text: "# Keep this comment\nrules: []\n", revision: "rev-1",
                                                     path: project, source: "project", valid: true, errors: [], warnings: [])]
            }
            let explicit = params["path"]?.stringValue
            let path = explicit.map { $0.hasPrefix("/") ? $0 : root.appendingPathComponent($0).path }
                ?? (ruleFiles?[project] != nil ? project : globalRulesPath)
            if let document = ruleFiles?[path] {
                value = document
            } else if explicit != nil {
                event = "failed"
                error = EngineErrorInfo(code: "file_unavailable", message: "Rules were not found.")
                value = [String: String]()
            } else {
                value = ConfigDocument(text: "rules:\n  - folder: Defaults\n    catch_all: true\n",
                                       revision: "default-rev", path: "", source: nil, valid: true, errors: [], warnings: [])
            }
        case "validate_config":
            value = ConfigDocument(text: params["text"]?.stringValue ?? "", revision: "rev-1", path: nil, source: nil, valid: true, errors: [], warnings: [])
        case "save_config":
            let root = URL(fileURLWithPath: params["root"]?.stringValue ?? "/tmp").resolvingSymlinksInPath()
            let requested = params["path"]?.stringValue ?? ".sorta/config"
            let path = requested.hasPrefix("/") ? requested : root.appendingPathComponent(requested).path
            let revision = params["revision"]?.stringValue ?? ""
            let current = ruleFiles?[path]
            if (current != nil && current?.revision != revision) || (current == nil && !revision.isEmpty)
                || (staleConfigRevision && revision != "rev-1") {
                event = "failed"
                error = EngineErrorInfo(code: "config_conflict", message: "Rules changed on disk. Reload before saving.")
            }
            let saved = ConfigDocument(text: params["text"]?.stringValue ?? "", revision: "rev-2", path: path,
                                       source: nil, valid: true, errors: [], warnings: [])
            if event == "completed" { ruleFiles?[path] = saved }
            value = saved
        case "cancel":
            value = ["cancel_requested": true]
        default:
            value = [String: String]()
        }
        let result = try Self.jsonValue(value)
        let response = EngineResponse(protocolVersion: 1, requestID: requestID, jobID: "job-\(requestID)", seq: 1, event: event, result: result, error: error)
        let events = AsyncThrowingStream<EngineResponse, Error> { continuation in
            continuation.yield(response)
            continuation.finish()
        }
        return EngineRequest(requestID: requestID, events: events)
    }

    func calls(for method: String) -> [[String: JSONValue]] { recorded.filter { $0.0 == method }.map(\.1) }
    func setRecoveryStatus(_ status: String?) { recoveryStatus = status }
    func setRuleFile(_ path: String, document: ConfigDocument?) { ruleFiles?[path] = document }

    private func makeDuplicateGroup(_ index: Int) -> DuplicateGroup {
        let count = duplicateMemberCount ?? 2
        let members = (0..<min(count, 100)).map { "group-\(index)/copy-\($0).txt" }
        return DuplicateGroup(id: "group-\(index)", keeper: members.first ?? "", members: members, size: 128, memberCount: count)
    }

    private static func jsonValue(_ value: any Encodable) throws -> JSONValue {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let data = try encoder.encode(AnyEncodable(value))
        return try JSONDecoder().decode(JSONValue.self, from: data)
    }
}

private struct AnyEncodable: Encodable {
    private let value: any Encodable
    init(_ value: any Encodable) { self.value = value }
    func encode(to encoder: Encoder) throws { try value.encode(to: encoder) }
}

@MainActor
@Suite
struct WorkspaceModelTests {
    @Test func globalRulesWithoutFolderProtectDraftAndKeepFolderSelectionSeparate() async throws {
        let root = try makeFolder()
        defer { try? FileManager.default.removeItem(at: root) }
        let global = root.appendingPathComponent("global")
        let transport = FixtureTransport(ruleFiles: [:], globalRulesPath: global.path)
        let model = makeModel(transport: transport, globalRulesURL: global)
        await model.connect()
        await model.openRules(.global)
        #expect(model.rootURL == nil)
        #expect(model.configText.contains("Defaults"))
        #expect(model.page == .rules)
        model.configText += "# Draft"
        model.useFolder(root)
        #expect(model.rootURL == nil)
        #expect(model.hasUnsavedRules)
        await model.saveRules()
        #expect(await transport.calls(for: "save_config").first?["path"]?.stringValue == global.path)
        model.useFolder(root)
        let saved = try #require(model.bookmarks.folders.first)
        #expect(model.currentFolderID == saved.id)
        #expect(model.page == .workspace)
        await model.openRules(.folder)
        model.configText += "# Local"
        model.removeSavedFolder(saved)
        #expect(model.currentFolderID == saved.id)
        #expect(model.hasUnsavedRules)
        await model.loadRules(discardChanges: true)
        model.removeSavedFolder(saved)
        #expect(model.currentFolderID == nil)
        #expect(model.rootURL == nil)
        #expect(model.bookmarks.folders.isEmpty)
    }

    @Test func changingDuplicateKeeperBlocksApplyingThePreviousPlan() async throws {
        let transport = FixtureTransport(duplicateGroupCount: 1)
        let model = makeModel(transport: transport)
        await model.connect()
        model.useFolder(try makeFolder(), saveBookmark: false)
        model.mode = .duplicates
        await model.analyze()
        model.selectAllChanges()
        #expect(model.canApply)
        model.chooseKeeper(groupID: "group-0", path: "group-0/copy-1.txt")
        #expect(model.duplicatePlanNeedsRebuild)
        #expect(model.canApply == false)
        await model.applySelected()
        #expect(await transport.calls(for: "apply").isEmpty)
    }
    @Test func recoveryOnlyShowsInterruptedWorkAndClearsResolvedState() async throws {
        let transport = FixtureTransport()
        let model = makeModel(transport: transport)
        await model.connect()
        model.useFolder(try makeFolder(), saveBookmark: false)
        await transport.setRecoveryStatus("needs_attention")
        await model.inspectRecovery()
        #expect(model.recoveryRecords.count == 1)
        await transport.setRecoveryStatus("committed")
        await model.inspectRecovery()
        #expect(model.recoveryRecords.isEmpty)
        #expect(model.state == .ready)
    }
    @Test func regularFolderBookmarkSurvivesStoreReload() throws {
        let defaultsName = "sorta-bookmark-tests-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: defaultsName)!
        let folder = try makeFolder()
        let firstStore = FolderBookmarkStore(defaults: defaults)
        try firstStore.add(folder)
        #expect(firstStore.folders.count == 1)
        #expect(firstStore.resolve(firstStore.folders[0])?.standardizedFileURL == folder.standardizedFileURL)

        let reloaded = FolderBookmarkStore(defaults: defaults)
        #expect(reloaded.folders.count == 1)
        #expect(reloaded.resolve(reloaded.folders[0])?.standardizedFileURL == folder.standardizedFileURL)
        defaults.removePersistentDomain(forName: defaultsName)
    }

    @Test func reviewValidationApplyAndHistoryUseEngineAuthority() async throws {
        let transport = FixtureTransport()
        let model = makeModel(transport: transport)
        await model.connect()
        #expect(model.connectedEngine?.protocolVersion == 1)

        let root = try makeFolder()
        model.useFolder(root, saveBookmark: false)
        await model.analyze()
        #expect(model.state == .reviewing)
        #expect(model.activePlan?.id == "plan-1")
        #expect(model.operations.map(\.id) == ["op-1"])

        model.updateSelection(["op-1"])
        #expect(model.selectedCount == 1)
        #expect(model.selectedBytes == 128)
        await model.applySelected()
        #expect(model.state == .completed)
        #expect(model.lastTransaction?.status == "committed")
        let calls = await transport.calls(for: "apply")
        #expect(calls.first?["plan_id"]?.stringValue == "plan-1")
        #expect(calls.first?["selection"]?.objectValue?["include"]?.arrayValue?.first?.stringValue == "op-1")
        #expect(calls.first?["idempotency_key"]?.stringValue != nil)
        model.selectAllChanges()
        #expect(model.canApply == false)
        await model.applySelected()
        #expect(await transport.calls(for: "apply").count == 1)
    }

    @Test func selectAllUsesCompactAllSelectionAndTracksPageExclusions() async throws {
        let transport = FixtureTransport(planOperationCount: 100_000, planTotalBytes: 12_800_000)
        let model = makeModel(transport: transport)
        await model.connect()
        model.useFolder(try makeFolder(), saveBookmark: false)
        await model.analyze()
        #expect(model.operations.count == 100)
        #expect(model.operationTotal == 100_000)

        model.selectAllChanges()
        #expect(model.allChangesSelected)
        #expect(model.selectedCount == 100_000)
        #expect(model.selectedBytes == 12_800_000)
        let visible = model.operations
        model.updateVisibleSelection(Set(visible.dropFirst().map(\.id)), visible: visible)
        #expect(model.selectedCount == 99_999)
        #expect(model.selectedBytes == 12_799_872)
        #expect(model.visibleSelectedOperationIDs(for: visible) == Set(visible.dropFirst().map(\.id)))

        await model.applySelected()
        #expect(model.state == .completed)
        let validation = await transport.calls(for: "validate").first
        let apply = await transport.calls(for: "apply").first
        for params in [validation, apply].compactMap({ $0 }) {
            let selection = params["selection"]?.objectValue
            #expect(selection?["all"] == .bool(true))
            #expect(selection?["include"] == nil)
            #expect(selection?["exclude"]?.arrayValue?.count == 1)
        }
    }

    @Test func allSelectionCanBeClearedAndRestoredAfterEveryVisibleRowIsExcluded() async throws {
        let transport = FixtureTransport(planOperationCount: 2)
        let model = makeModel(transport: transport)
        await model.connect()
        model.useFolder(try makeFolder(), saveBookmark: false)
        await model.analyze()
        let visible = model.operations
        #expect(visible.count == 2)

        model.selectAllChanges()
        model.updateVisibleSelection([], visible: visible)
        #expect(model.selectedCount == 0)
        #expect(model.allChangesSelected)

        model.selectAllChanges()
        #expect(model.selectedCount == 2)
        #expect(model.selectedBytes == 256)
        #expect(model.excludedOperationIDs.isEmpty)

        model.updateVisibleSelection([], visible: visible)
        model.clearSelection()
        #expect(model.selectedCount == 0)
        #expect(!model.allChangesSelected)
    }

    @Test func duplicateGroupsAndMembersPageWhileKeeperChoicesPersist() async throws {
        let transport = FixtureTransport(duplicateGroupCount: 30, duplicateMemberCount: 250)
        let model = makeModel(transport: transport)
        await model.connect()
        model.useFolder(try makeFolder(), saveBookmark: false)
        model.mode = .duplicates
        await model.analyze()
        #expect(model.duplicateGroupTotal == 30)
        #expect(model.duplicateGroups.count == 25)
        #expect(model.duplicateGroupNextCursor == 25)

        let firstGroup = try #require(model.duplicateGroups.first)
        let firstMemberPage = model.duplicateMemberPage(for: firstGroup)
        #expect(firstMemberPage.members.count == 100)
        #expect(firstMemberPage.total == 250)
        #expect(firstMemberPage.nextCursor == 100)
        model.chooseKeeper(groupID: firstGroup.id, path: "group-0/copy-99.txt")

        await model.loadNextDuplicateMembers(groupID: firstGroup.id)
        let secondMemberPage = model.duplicateMemberPage(for: firstGroup)
        #expect(secondMemberPage.cursor == 100)
        #expect(secondMemberPage.members.first == "group-0/copy-100.txt")
        #expect(secondMemberPage.canGoBack)
        model.chooseKeeper(groupID: firstGroup.id, path: "group-0/copy-199.txt")
        await model.loadPreviousDuplicateMembers(groupID: firstGroup.id)
        #expect(model.duplicateMemberPage(for: firstGroup).cursor == 0)
        #expect(model.duplicateKeepers[firstGroup.id] == "group-0/copy-199.txt")

        await model.loadNextDuplicateGroups()
        #expect(model.duplicateGroupCursor == 25)
        #expect(model.duplicateGroups.count == 5)
        #expect(model.duplicateGroupCanGoBack)
        await model.loadPreviousDuplicateGroups()
        #expect(model.duplicateGroupCursor == 0)
        #expect(model.duplicateGroups.first?.id == firstGroup.id)
        #expect(model.duplicateKeepers[firstGroup.id] == "group-0/copy-199.txt")

        let memberRequests = await transport.calls(for: "duplicate_members")
        #expect(memberRequests.map { $0["cursor"]?.intValue } == [100, 0])
        let groupRequests = await transport.calls(for: "duplicate_groups")
        #expect(groupRequests.map { $0["cursor"]?.intValue } == [25, 0])
    }

    @Test func clarificationContinuationIncludesAnswerAndPreservesQuestionState() async throws {
        let transport = FixtureTransport(asksClarification: true, clarificationQuestionCount: 2)
        let model = makeModel(transport: transport)
        await model.connect()
        model.useFolder(try makeFolder(), saveBookmark: false)
        model.mode = .goal
        model.instruction = "Group by project"
        await model.analyze()
        #expect(model.state == .needsClarification)
        #expect(model.clarificationQuestions == ["Which year should Sorta use?", "What category should I use (2)?"])

        await model.submitClarification(["Use 2024"])
        #expect(model.state == .needsClarification)
        #expect((await transport.calls(for: "plan")).count == 1)
        await model.submitClarification(["Use 2024", "Use invoices"])
        #expect(model.state == .reviewing)
        let calls = await transport.calls(for: "plan")
        #expect(calls.count == 2)
        #expect(calls[1]["continuation_id"]?.stringValue == "continuation-1")
        #expect(calls[1]["answers"]?.arrayValue?.compactMap(\.stringValue) == ["Use 2024", "Use invoices"])
        #expect(calls[1]["instruction"]?.stringValue == "Group by project")
    }

    @Test func obsoletePlanCannotReplaceWorkspaceAfterFolderChanges() async throws {
        let transport = FixtureTransport(planDelay: 120_000_000)
        let model = makeModel(transport: transport)
        await model.connect()
        let first = try makeFolder()
        let second = try makeFolder()
        model.useFolder(first, saveBookmark: false)
        let analysis = Task { await model.analyze() }
        try await Task.sleep(nanoseconds: 20_000_000)
        model.useFolder(second, saveBookmark: false)
        await analysis.value
        #expect(model.rootURL?.path == second.path)
        #expect(model.activePlan == nil)
        #expect(model.state == .ready)
    }

    @Test func rawRulesAndRevisionArePassedThroughWithoutReformatting() async throws {
        let transport = FixtureTransport()
        let model = makeModel(transport: transport)
        await model.connect()
        model.useFolder(try makeFolder(), saveBookmark: false)
        await model.loadRules()
        #expect(model.configText.hasPrefix("# Keep this comment"))
        model.configText = "# Keep this comment exactly\nrules: []\n"
        await model.saveRules()
        #expect(model.configDocument?.revision == "rev-2")
        let saves = await transport.calls(for: "save_config")
        #expect(saves.first?["revision"]?.stringValue == "rev-1")
        #expect(saves.first?["text"]?.stringValue == "# Keep this comment exactly\nrules: []\n")
    }

    @Test func inheritedRulesCreateAProjectOverrideWithoutChangingGlobalRules() async throws {
        let root = try makeFolder()
        defer { try? FileManager.default.removeItem(at: root) }
        let global = URL(fileURLWithPath: "/tmp/sorta-global-\(UUID().uuidString)/config")
        let shared = ruleDocument("rules:\n  - folder: Shared\n    catch_all: true\n", revision: "global-1", path: global.path)
        let transport = FixtureTransport(ruleFiles: [global.path: shared], globalRulesPath: global.path)
        let model = makeModel(transport: transport, globalRulesURL: global)
        await model.connect()
        model.useFolder(root, saveBookmark: false)
        await model.loadRules()
        #expect(model.effectiveRuleSource == .global)
        #expect(model.ruleEditingScope == .folder)
        #expect(model.isNewRulesTarget)
        #expect(model.canSaveRules)
        #expect(model.configText == shared.text)

        model.configText = "rules:\n  - folder: Local\n    catch_all: true\n"
        await model.selectRulesScope(.global)
        #expect(model.ruleEditingScope == .folder)
        #expect(model.hasUnsavedRules)
        await model.loadRules()
        #expect(model.configText.contains("Local"))
        await model.saveRules()
        let save = try #require(await transport.calls(for: "save_config").first)
        #expect(save["path"]?.stringValue == ".sorta/config")
        #expect(save["revision"]?.stringValue == "")
        #expect(model.effectiveRuleSource == .folder)
        #expect(!model.isNewRulesTarget)
        await model.selectRulesScope(.global)
        #expect(model.configText == shared.text)
        #expect(model.effectiveRuleSource == .global)
        await model.openRules(.folder)
        #expect(model.effectiveRuleSource == .folder)
    }

    @Test func editingGlobalRulesNeverPinsOrganizeToTheGlobalFile() async throws {
        let root = try makeFolder()
        defer { try? FileManager.default.removeItem(at: root) }
        let projectPath = root.resolvingSymlinksInPath().appendingPathComponent(".sorta/config").path
        let global = URL(fileURLWithPath: "/tmp/sorta-global-\(UUID().uuidString)/config")
        let project = ruleDocument("rules:\n  - folder: Local\n    catch_all: true\n", revision: "project-1", path: projectPath)
        let shared = ruleDocument("rules:\n  - folder: Shared\n    catch_all: true\n", revision: "global-1", path: global.path)
        let transport = FixtureTransport(ruleFiles: [projectPath: project, global.path: shared], globalRulesPath: global.path)
        let model = makeModel(transport: transport, globalRulesURL: global)
        await model.connect()
        model.useFolder(root, saveBookmark: false)
        await model.loadRules()
        #expect(model.effectiveRuleSource == .folder)
        await model.selectRulesScope(.global)
        #expect(model.configText == shared.text)
        #expect(model.effectiveRuleSource == .global)
        model.configText += "# global edit\n"
        await model.saveRules()
        let save = try #require(await transport.calls(for: "save_config").first)
        #expect(save["path"]?.stringValue == global.path)
        #expect(save["revision"]?.stringValue == "global-1")
        #expect(model.effectiveRuleSource == .global)
        await model.openRules(.folder)
        #expect(model.effectiveConfigDocument?.text == project.text)
        await model.analyze()
        let plan = try #require(await transport.calls(for: "plan").last)
        #expect(plan["config_path"] == nil)
        #expect(plan["config_text"] == nil)
    }

    @Test func missingAndRemovedRuleFilesDoNotOverwriteConcurrentChanges() async throws {
        let root = try makeFolder()
        defer { try? FileManager.default.removeItem(at: root) }
        let projectPath = root.resolvingSymlinksInPath().appendingPathComponent(".sorta/config").path
        let global = URL(fileURLWithPath: "/tmp/sorta-global-\(UUID().uuidString)/config")
        let transport = FixtureTransport(ruleFiles: [:], globalRulesPath: global.path)
        let model = makeModel(transport: transport, globalRulesURL: global)
        await model.connect()
        model.useFolder(root, saveBookmark: false)
        await model.loadRules()
        #expect(model.effectiveRuleSource == .defaults)
        await model.selectRulesScope(.global)
        #expect(model.isNewRulesTarget)
        model.configText += "# my draft\n"
        let concurrent = ruleDocument("rules:\n  - folder: Other\n    catch_all: true\n", revision: "other-1", path: global.path)
        await transport.setRuleFile(global.path, document: concurrent)
        await model.saveRules()
        #expect(model.hasUnsavedRules)
        #expect(model.statusMessage.contains("not saved"))
        #expect(await transport.calls(for: "save_config").first?["revision"]?.stringValue == "")
        await model.loadRules(discardChanges: true)
        #expect(model.configText == concurrent.text)
        #expect(!model.isNewRulesTarget)

        await model.selectRulesScope(.folder)
        let project = ruleDocument("rules:\n  - folder: Local\n    catch_all: true\n", revision: "project-1", path: projectPath)
        await transport.setRuleFile(projectPath, document: project)
        await model.loadRules()
        model.configText += "# edit\n"
        await transport.setRuleFile(projectPath, document: nil)
        await model.saveRules()
        #expect(model.hasUnsavedRules)
        #expect(model.statusMessage.contains("not saved"))
        #expect(await transport.calls(for: "save_config").last?["revision"]?.stringValue == "project-1")
    }

    @Test func realHelperKeepsFolderRulesEffectiveWhileEditingGlobalRules() async throws {
        guard let engine = ProcessInfo.processInfo.environment["SORTA_TEST_ENGINE"] else { return }
        let base = try makeFolder()
        defer { try? FileManager.default.removeItem(at: base) }
        let root = base.appendingPathComponent("folder", isDirectory: true)
        let global = base.appendingPathComponent("global/config")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: global.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("rules:\n  - folder: Shared\n    catch_all: true\n".utf8).write(to: global)
        try Data("sample".utf8).write(to: root.appendingPathComponent("hello.txt"))
        let client = EngineClient(executableURL: URL(fileURLWithPath: engine), launchArguments: [
            "--data-dir", base.appendingPathComponent("data").path,
            "--cache-dir", base.appendingPathComponent("cache").path,
            "--global-config", global.path,
        ])
        let model = WorkspaceModel(transport: client, credentials: MemoryCredentials(), globalRulesURL: global)
        await model.connect()
        model.useFolder(root, saveBookmark: false)
        await model.loadRules()
        #expect(model.effectiveRuleSource == .global)
        model.configText = "rules:\n  - folder: Local\n    catch_all: true\n"
        await model.saveRules()
        #expect(model.statusMessage == "Rules saved.")
        #expect(model.effectiveRuleSource == .folder)
        await model.selectRulesScope(.global)
        #expect(model.configText.contains("Shared"))
        model.configText = "rules:\n  - folder: ChangedGlobal\n    catch_all: true\n"
        await model.saveRules()
        #expect(model.statusMessage == "Rules saved.")
        #expect(model.effectiveRuleSource == .global)
        await model.openRules(.folder)
        #expect(model.effectiveRuleSource == .folder)
        model.returnToFolder(.workspace)
        await model.analyze()
        #expect(model.operations.contains { $0.destination == "Local/hello.txt" })
        await client.shutdown(gracefulTimeout: 1)
    }

    @Test func historyAndTransactionDetailsStayPaged() async throws {
        let transport = FixtureTransport()
        let model = makeModel(transport: transport)
        await model.connect()
        model.useFolder(try makeFolder(), saveBookmark: false)
        await model.loadHistory()
        #expect(model.historyRecords.count == 1)
        #expect(model.historyTotal == 50)
        #expect(model.selectedTransactionOperationTotal == 300)
        #expect(model.selectedTransactionOperations.count == 1)
        #expect(model.selectedTransactionOperationNextCursor == 100)

        await model.loadMoreTransactionOperations()
        #expect(model.selectedTransactionOperations.count == 1)
        #expect(model.selectedTransactionOperationCanGoBack)
        #expect(model.selectedTransactionOperationNextCursor == 200)

        await model.loadNextHistoryPage()
        #expect(model.historyRecords.count == 1)
        #expect(model.historyRecords.first?.id == "tx-25")
        #expect(model.historyCanGoBack)
        #expect(model.historyNextCursor == nil)
    }

    @Test func closingPreviewClearsSelectionWithoutTouchingFiles() async throws {
        let transport = FixtureTransport()
        let model = makeModel(transport: transport)
        await model.connect()
        #expect(model.statusMessage.isEmpty)
        model.useFolder(try makeFolder(), saveBookmark: false)
        #expect(model.statusMessage.isEmpty)
        await model.analyze()
        model.selectAllChanges()
        model.closePreview()
        #expect(model.activePlan == nil)
        #expect(model.selectedCount == 0)
        #expect(!model.canApply)
        #expect(await transport.calls(for: "apply").isEmpty)
    }

    @Test func draftsProtectFolderBoundariesAndSavingInvalidatesPreview() async throws {
        let transport = FixtureTransport()
        let model = makeModel(transport: transport)
        await model.connect()
        let first = try makeFolder()
        let second = try makeFolder()
        model.useFolder(first, saveBookmark: false)
        await model.analyze()
        model.selectAllChanges()
        await model.loadRules()
        #expect(model.statusMessage.isEmpty)
        model.configText += "# edited"
        #expect(!model.canApply)
        model.useFolder(second, saveBookmark: false)
        #expect(model.rootURL?.path == first.path)
        #expect(model.hasUnsavedRules)
        await model.saveRules()
        #expect(model.activePlan == nil)
        #expect(model.statusMessage == "Rules saved.")
        model.useFolder(second, saveBookmark: false)
        #expect(model.rootURL?.path == second.path)
        #expect(model.configDocument == nil)
        #expect(model.configText.isEmpty)
    }

    @Test func selectingFileIncludesItsRequiredFoldersAndUncheckingParentClearsChildren() async throws {
        guard let path = ProcessInfo.processInfo.environment["SORTA_TEST_ENGINE"] else { return }
        let root = try makeFolder()
        defer { try? FileManager.default.removeItem(at: root) }
        let metadata = root.appendingPathComponent(".sorta")
        try FileManager.default.createDirectory(at: metadata, withIntermediateDirectories: true)
        try Data("rules:\n  - folder: Documents/Notes\n    keywords: [.txt]\n".utf8).write(to: metadata.appendingPathComponent("config"))
        try Data("sample".utf8).write(to: root.appendingPathComponent("hello.txt"))
        let client = EngineClient(executableURL: URL(fileURLWithPath: path))
        defer { Task { await client.shutdown(gracefulTimeout: 1) } }
        let model = WorkspaceModel(transport: client, credentials: MemoryCredentials())
        await model.connect()
        model.useFolder(root, saveBookmark: false)
        await model.analyze()
        let file = try #require(model.operations.first { $0.kind == "move" })
        let parent = try #require(model.operations.first { $0.destination == "Documents" })
        model.setIncluded(file, true)
        #expect(model.selectedCount == 3)
        model.setIncluded(parent, false)
        #expect(model.selectedCount == 0)
        model.selectAllChanges()
        model.setIncluded(parent, false)
        #expect(model.selectedCount == 0)
        model.setIncluded(file, true)
        #expect(model.selectedCount == 3)
    }

    private func makeModel(transport: FixtureTransport, globalRulesURL: URL = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".sorta/config")) -> WorkspaceModel {
        let defaults = UserDefaults(suiteName: "sorta-tests-\(UUID().uuidString)")!
        return WorkspaceModel(transport: transport, credentials: MemoryCredentials(), bookmarks: FolderBookmarkStore(defaults: defaults), defaults: defaults, globalRulesURL: globalRulesURL)
    }

    private func ruleDocument(_ text: String, revision: String, path: String) -> ConfigDocument {
        ConfigDocument(text: text, revision: revision, path: path, source: nil, valid: true, errors: [], warnings: [])
    }

    private func makeFolder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("sorta-workspace-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }
}
