import Combine
import Foundation

public enum RuleEditingScope: String, CaseIterable, Sendable {
    case folder
    case global
}

public enum EffectiveRuleSource: Equatable, Sendable {
    case folder
    case global
    case defaults
    case other
}

@MainActor
public final class WorkspaceModel: ObservableObject {
    @Published public private(set) var state: WorkspaceState = .disconnected
    @Published public private(set) var connectedEngine: EngineHello?
    @Published public private(set) var rootURL: URL?
    @Published public private(set) var currentFolderID: UUID?
    @Published public var page: WorkspacePage = .workspace
    @Published public var mode: SortMode = .rules
    @Published public var renameCase: RenameCase = .lower
    @Published public var instruction = ""
    @Published public var modelName: String {
        didSet { defaults.set(modelName, forKey: AppStorageSettings.modelKey) }
    }
    @Published public var baseURL: String {
        didSet { defaults.set(baseURL, forKey: AppStorageSettings.baseURLKey) }
    }
    @Published public private(set) var progress: ProgressSnapshot?
    @Published public private(set) var activePlan: Plan?
    @Published public private(set) var operations: [Operation] = []
    @Published public private(set) var operationTotal = 0
    @Published public private(set) var currentCursor = 0
    @Published public private(set) var nextCursor: Int?
    @Published public private(set) var canGoBack = false
    @Published public var selectedOperationIDs: Set<String> = []
    @Published public private(set) var allChangesSelected = false
    @Published public private(set) var excludedOperationIDs: Set<String> = []
    @Published public private(set) var selectedBytes: Int64 = 0
    @Published public private(set) var selectedCount = 0
    @Published public private(set) var duplicateKeepers: [String: String] = [:]
    @Published public private(set) var duplicatePlanNeedsRebuild = false
    @Published public private(set) var duplicateGroups: [DuplicateGroup] = []
    @Published public private(set) var duplicateGroupTotal = 0
    @Published public private(set) var duplicateGroupCursor = 0
    @Published public private(set) var duplicateGroupNextCursor: Int?
    @Published public private(set) var duplicateGroupCanGoBack = false
    @Published public private(set) var duplicateMemberPages: [String: DuplicateMemberViewPage] = [:]
    @Published public private(set) var isLoadingDuplicateDetails = false
    @Published public private(set) var historyRecords: [TransactionRecord] = []
    @Published public private(set) var historyTotal = 0
    @Published public private(set) var historyNextCursor: Int?
    @Published public private(set) var historyCanGoBack = false
    @Published public private(set) var selectedTransaction: TransactionRecord?
    @Published public private(set) var selectedTransactionOperations: [Operation] = []
    @Published public private(set) var selectedTransactionOperationTotal = 0
    @Published public private(set) var selectedTransactionOperationNextCursor: Int?
    @Published public private(set) var selectedTransactionOperationCanGoBack = false
    @Published public private(set) var configDocument: ConfigDocument?
    @Published public var configText = ""
    @Published public private(set) var configValidation: ConfigDocument?
    @Published public private(set) var effectiveConfigDocument: ConfigDocument?
    @Published public private(set) var ruleEditingScope: RuleEditingScope = .folder
    @Published public private(set) var isNewRulesTarget = false
    @Published public private(set) var isLoadingRules = false
    @Published public private(set) var statusMessage = ""
    @Published public private(set) var activeJobID: String?
    @Published public private(set) var activeRequestID: String?
    @Published public private(set) var apiKeyConfigured = false
    @Published public var isTextEditingFocus = false
    @Published public private(set) var lastTransaction: TransactionRecord?
    @Published public private(set) var recoveryRecords: [TransactionRecord] = []

    public let bookmarks: FolderBookmarkStore
    private let transport: any EngineTransport
    private let credentials: any CredentialStore
    private let defaults: UserDefaults
    public let globalRulesURL: URL
    private var generation = 0
    private var cursorHistory: [Int] = []
    private var duplicateGroupCursorHistory: [Int] = []
    private var duplicateMemberCursorHistory: [String: [Int]] = [:]
    private var historyCursorHistory: [Int] = []
    private var historyCursor = 0
    private var transactionOperationCursorHistory: [Int] = []
    private var transactionOperationCursor = 0
    private var selectedOperationCache: [String: Operation] = [:]
    private var excludedOperationBytes: [String: Int64] = [:]
    private var rulesLoadID = UUID()
    private var scopedRoot: URL?
    private var cancelWhenRequestAvailable = false

    public init(
        transport: any EngineTransport = EngineClient(),
        credentials: any CredentialStore = KeychainCredentialStore(),
        bookmarks: FolderBookmarkStore = FolderBookmarkStore(),
        defaults: UserDefaults = .standard,
        globalRulesURL: URL = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".sorta/config")
    ) {
        self.transport = transport
        self.credentials = credentials
        self.bookmarks = bookmarks
        self.defaults = defaults
        self.globalRulesURL = globalRulesURL.standardizedFileURL
        self.modelName = defaults.string(forKey: AppStorageSettings.modelKey) ?? "openai/gpt-oss-20b"
        self.baseURL = defaults.string(forKey: AppStorageSettings.baseURLKey) ?? "https://api.groq.com/openai/v1/"
    }

    @Published public private(set) var isSavingRules = false
    public var hasUnsavedRules: Bool { configDocument.map { $0.text != configText } ?? false }
    public var canSaveRules: Bool {
        configDocument != nil && (hasUnsavedRules || isNewRulesTarget) && !isSavingRules && !isLoadingRules && !isBusy
    }
    public var effectiveRuleSource: EffectiveRuleSource? {
        guard let effectiveConfigDocument else { return nil }
        if ruleEditingScope == .global { return isNewRulesTarget ? .defaults : .global }
        guard let rootURL else { return nil }
        return ruleSource(for: effectiveConfigDocument, root: rootURL)
    }
    public func dismissMessage() { statusMessage = "" }

    public func closePreview() {
        guard !isBusy else { return }
        generation += 1
        clearPlan()
        statusMessage = ""
        state = connectedEngine == nil ? .disconnected : .ready
    }

    public var rootPath: String? { rootURL?.path }
    public var isBusy: Bool { state.isBusy || isLoadingDuplicateDetails }
    public var hasPlan: Bool { activePlan != nil }
    public var canApply: Bool { !isBusy && !hasUnsavedRules && !isSavingRules && activePlan != nil && selectedCount > 0 && state == .reviewing && !duplicatePlanNeedsRebuild }
    public var selectedOperations: [Operation] { selectedOperationIDs.compactMap { selectedOperationCache[$0] } }
    public var activeWarnings: [String] { activePlan?.warnings ?? [] }
    public var clarificationQuestions: [String] { activePlan?.questions ?? [] }

    public func connect() async {
        do {
            let hello: EngineHello = try await requestValue("hello", params: [:])
            guard hello.protocolVersion == 1 else { throw EngineProtocolError.unsupportedProtocol(hello.protocolVersion) }
            connectedEngine = hello
            state = .ready
            statusMessage = ""
        } catch {
            connectedEngine = nil
            state = .failed(error.localizedDescription)
            statusMessage = error.localizedDescription
        }
    }

    public func useFolder(_ url: URL, saveBookmark: Bool = true) {
        useFolder(url, saveBookmark: saveBookmark, savedFolderID: nil)
    }

    private func useFolder(_ url: URL, saveBookmark: Bool, savedFolderID: UUID?) {
        let candidate = url.standardizedFileURL
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: candidate.path, isDirectory: &isDirectory), isDirectory.boolValue else {
            statusMessage = "That location is not an available folder."
            return
        }
        if rootURL?.resolvingSymlinksInPath() == candidate.resolvingSymlinksInPath() {
            returnToFolder(.workspace)
            guard page == .workspace else { return }
            if saveBookmark {
                do { try bookmarks.add(candidate) }
                catch { statusMessage = "Folder opened. Could not save its bookmark: \(error.localizedDescription)" }
            }
            currentFolderID = savedFolderID ?? matchingSavedFolderID(for: candidate)
            return
        }
        guard !isSavingRules, !hasUnsavedRules else {
            page = .rules
            statusMessage = "Save or discard your rule changes before switching folders."
            return
        }
        clearRulesEditor()
        lastTransaction = nil
        let wasBusy = state.isBusy || activeRequestID != nil
        let currentJob = activeJobID
        if scopedRoot != nil { scopedRoot?.stopAccessingSecurityScopedResource() }
        _ = candidate.startAccessingSecurityScopedResource()
        scopedRoot = candidate
        rootURL = candidate
        currentFolderID = savedFolderID ?? matchingSavedFolderID(for: candidate)
        generation += 1
        clearPlan()
        historyRecords = []
        historyTotal = 0
        historyNextCursor = nil
        historyCanGoBack = false
        historyCursor = 0
        historyCursorHistory = []
        recoveryRecords = []
        selectedTransaction = nil
        selectedTransactionOperations = []
        selectedTransactionOperationTotal = 0
        selectedTransactionOperationNextCursor = nil
        selectedTransactionOperationCanGoBack = false
        transactionOperationCursorHistory = []
        transactionOperationCursor = 0
        page = .workspace
        if wasBusy {
            state = .analyzing
            activeJobID = currentJob
            statusMessage = "Stopping the previous analysis before switching folders…"
            cancelWhenRequestAvailable = activeRequestID == nil
            Task { [weak self] in
                guard let self else { return }
                await self.cancelCurrentJob()
                let stopped = await self.waitForSafeStop(timeoutSeconds: 30)
                if stopped {
                    self.state = self.connectedEngine == nil ? .disconnected : .ready
                    self.statusMessage = ""
                } else {
                    self.state = .recoveryRequired("The previous engine job did not stop before the timeout.")
                    self.statusMessage = "Reconnect to the engine and inspect recovery before analyzing this folder."
                }
            }
        } else {
            state = connectedEngine == nil ? .disconnected : .ready
            statusMessage = ""
        }
        if saveBookmark {
            do {
                try bookmarks.add(candidate)
                currentFolderID = savedFolderID ?? matchingSavedFolderID(for: candidate)
            }
            catch { statusMessage = "Folder opened. Could not save its bookmark: \(error.localizedDescription)" }
        }
    }

    public func openSavedFolder(_ folder: SavedFolder) {
        guard let url = bookmarks.resolve(folder) else {
            statusMessage = "The saved folder bookmark is stale. Choose the folder again."
            return
        }
        useFolder(url, saveBookmark: false, savedFolderID: folder.id)
    }

    private func matchingSavedFolderID(for url: URL) -> UUID? {
        let canonical = url.resolvingSymlinksInPath().standardizedFileURL
        return bookmarks.folders.first {
            bookmarks.resolve($0)?.resolvingSymlinksInPath().standardizedFileURL == canonical
        }?.id
    }

    public func removeSavedFolder(_ folder: SavedFolder) {
        guard currentFolderID == folder.id else { bookmarks.remove(folder); return }
        guard !isBusy, !isSavingRules, !isLoadingRules, activeRequestID == nil, !hasUnsavedRules else {
            statusMessage = "Finish your current work and save or discard rule changes before removing this folder."
            return
        }
        bookmarks.remove(folder)
        scopedRoot?.stopAccessingSecurityScopedResource()
        scopedRoot = nil
        rootURL = nil
        currentFolderID = nil
        clearRulesEditor()
        generation += 1
        clearPlan()
        lastTransaction = nil
        historyRecords = []
        historyTotal = 0
        historyNextCursor = nil
        historyCanGoBack = false
        historyCursor = 0
        historyCursorHistory = []
        recoveryRecords = []
        selectedTransaction = nil
        selectedTransactionOperations = []
        selectedTransactionOperationTotal = 0
        selectedTransactionOperationNextCursor = nil
        selectedTransactionOperationCanGoBack = false
        transactionOperationCursorHistory = []
        transactionOperationCursor = 0
        state = connectedEngine == nil ? .disconnected : .ready
        page = .workspace
        statusMessage = "Folder removed from the sidebar."
    }

    public func returnToFolder(_ page: WorkspacePage) {
        guard page == .workspace || page == .history else { return }
        guard !isSavingRules else { statusMessage = "Wait for rules to finish saving."; return }
        if ruleEditingScope == .global {
            guard !hasUnsavedRules else {
                self.page = .rules
                statusMessage = "Save or discard your global rule changes before returning to the folder."
                return
            }
            clearRulesEditor()
        } else if isLoadingRules {
            rulesLoadID = UUID()
            isLoadingRules = false
        }
        self.page = page
        statusMessage = ""
    }

    private func clearRulesEditor() {
        rulesLoadID = UUID()
        isLoadingRules = false
        configDocument = nil
        effectiveConfigDocument = nil
        ruleEditingScope = .folder
        isNewRulesTarget = false
        configValidation = nil
        configText = ""
    }

    public func analyze(continuationID: String? = nil, answers: [String] = []) async {
        guard !hasUnsavedRules, !isSavingRules else {
            page = .rules
            statusMessage = "Save or discard your rule changes before previewing."
            return
        }
        guard let rootURL else { statusMessage = "Choose a folder before analyzing."; return }
        guard connectedEngine != nil else { statusMessage = "The engine is not connected."; return }
        generation += 1
        let requestGeneration = generation
        let keepers = duplicateKeepers
        state = .analyzing
        progress = ProgressSnapshot(stage: "Preparing", message: "Starting analysis…")
        statusMessage = ""
        activeJobID = nil
        clearPlan(keepKeepers: true)
        do {
            var params: [String: JSONValue] = [
                "root": .string(rootURL.path),
                "mode": .string(mode.rawValue),
                "model": .string(modelName),
                "base_url": .string(baseURL),
                "hints": .array([]),
            ]
            if mode == .rename { params["case"] = .string(renameCase.rawValue) }
            if mode.usesAI {
                params["instruction"] = .string(instruction.trimmingCharacters(in: .whitespacesAndNewlines))
                if let key = try await credentials.read(), !key.isEmpty { params["api_key"] = .string(key) }
                if !answers.isEmpty { params["answers"] = .strings(answers) }
                if let continuationID { params["continuation_id"] = .string(continuationID) }
            }
            if mode == .duplicates && !keepers.isEmpty {
                params["keepers"] = .object(keepers.mapValues(JSONValue.string))
            }
            let plan: Plan = try await requestValue("plan", params: params) { [weak self] response in
                guard let self, self.generation == requestGeneration else { return }
                self.captureProgress(response)
            }
            guard generation == requestGeneration else { finishObsoleteRequestIfNeeded(root: rootURL); return }
            activePlan = plan
            duplicatePlanNeedsRebuild = false
            resetDuplicateReview(for: plan, preserveKeepers: mode == .duplicates)
            statusMessage = ""
            if let questions = plan.questions, !questions.isEmpty {
                state = .needsClarification
                operations = []
                operationTotal = 0
                nextCursor = nil
            } else {
                state = .reviewing
                cursorHistory = []
                currentCursor = 0
                let first = plan.operations ?? []
                let serverTotal = plan.operationCount ?? first.count
                guard serverTotal >= 0 else { throw EngineProtocolError.malformedFrame("plan operation_count was negative") }
                operationTotal = serverTotal
                if first.isEmpty && serverTotal > 0 {
                    try await loadPage(cursor: 0, generation: requestGeneration)
                } else {
                    operations = Array(first.prefix(AppStorageSettings.operationPageSize))
                    recordSelectedOperationDetails(operations)
                    nextCursor = try usableCursor(plan.nextCursor ?? (operations.count < serverTotal ? operations.count : nil), total: serverTotal)
                }
                refreshSelectionTotals()
            }
            progress = nil
        } catch {
            guard generation == requestGeneration else { finishObsoleteRequestIfNeeded(root: rootURL); return }
            progress = nil
            activeJobID = nil
            state = .failed(error.localizedDescription)
            statusMessage = error.localizedDescription
        }
    }

    public func submitClarification(_ answers: [String]) async {
        guard let continuation = activePlan?.continuationID else {
            statusMessage = "The engine did not provide a continuation for this question. Analyze again."
            return
        }
        let expectedCount = activePlan?.questions?.count ?? 0
        guard !answers.isEmpty, answers.count == expectedCount else {
            statusMessage = "Answer each question before continuing."
            return
        }
        let cleaned = answers.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        guard cleaned.allSatisfy({ !$0.isEmpty }) else {
            statusMessage = "Enter an answer for each question before continuing."
            return
        }
        await analyze(continuationID: continuation, answers: cleaned)
    }

    public func chooseKeeper(groupID: String, path: String) {
        guard duplicateKeepers[groupID] != path else { return }
        duplicateKeepers[groupID] = path
        duplicatePlanNeedsRebuild = true
        statusMessage = "Update the preview to use the copy you picked."
    }

    public func rebuildDuplicatePlan() async { await analyze() }

    public func loadNextDuplicateGroups() async {
        guard let cursor = duplicateGroupNextCursor, let plan = activePlan else { return }
        duplicateGroupCursorHistory.append(duplicateGroupCursor)
        await fetchDuplicateGroups(planID: plan.id, cursor: cursor)
    }

    public func loadPreviousDuplicateGroups() async {
        guard let plan = activePlan, let cursor = duplicateGroupCursorHistory.popLast() else { return }
        await fetchDuplicateGroups(planID: plan.id, cursor: cursor)
    }

    public func duplicateMemberPage(for group: DuplicateGroup) -> DuplicateMemberViewPage {
        duplicateMemberPages[group.id] ?? DuplicateMemberViewPage(
            members: group.members, cursor: 0,
            total: max(group.memberCount ?? group.members.count, group.members.count),
            nextCursor: group.members.count < (group.memberCount ?? group.members.count) ? group.members.count : nil,
            canGoBack: false
        )
    }

    public func loadNextDuplicateMembers(groupID: String) async {
        guard let page = duplicateMemberPages[groupID], let cursor = page.nextCursor else { return }
        duplicateMemberCursorHistory[groupID, default: []].append(page.cursor)
        await fetchDuplicateMembers(groupID: groupID, cursor: cursor)
    }

    public func loadPreviousDuplicateMembers(groupID: String) async {
        guard let cursor = duplicateMemberCursorHistory[groupID]?.popLast() else { return }
        await fetchDuplicateMembers(groupID: groupID, cursor: cursor)
    }

    public func loadNextPage() async {
        guard let cursor = nextCursor else { return }
        cursorHistory.append(currentCursor)
        do { try await loadPage(cursor: cursor, generation: generation) }
        catch { cursorHistory.removeLast(); statusMessage = error.localizedDescription }
    }

    public func loadPreviousPage() async {
        guard let cursor = cursorHistory.popLast() else { return }
        do { try await loadPage(cursor: cursor, generation: generation) }
        catch { statusMessage = error.localizedDescription }
    }

    public func selectCurrentPage() {
        if allChangesSelected {
            for operation in operations {
                excludedOperationIDs.remove(operation.id)
                excludedOperationBytes.removeValue(forKey: operation.id)
            }
        } else {
            for operation in operations { selectedOperationIDs.insert(operation.id) }
        }
        refreshSelectionTotals()
    }

    public func selectAllChanges() {
        allChangesSelected = true
        selectedOperationIDs.removeAll()
        excludedOperationIDs.removeAll()
        excludedOperationBytes.removeAll()
        refreshSelectionTotals()
    }

    public func clearSelection() {
        allChangesSelected = false
        selectedOperationIDs.removeAll()
        excludedOperationIDs.removeAll()
        excludedOperationBytes.removeAll()
        refreshSelectionTotals()
    }

    public func updateSelection(_ ids: Set<String>) {
        allChangesSelected = false
        excludedOperationIDs.removeAll()
        excludedOperationBytes.removeAll()
        selectedOperationIDs = ids
        refreshSelectionTotals()
    }

    public func visibleSelectedOperationIDs(for visible: [Operation]) -> Set<String> {
        let visibleIDs = Set(visible.map(\.id))
        if allChangesSelected { return visibleIDs.subtracting(excludedOperationIDs) }
        return selectedOperationIDs.intersection(visibleIDs)
    }

    /// Include required folders already shown in this preview. The engine
    /// still validates dependencies that extend beyond the loaded page.
    public func setIncluded(_ operation: Operation, _ included: Bool) {
        guard !isBusy, state == .reviewing else { return }
        var affected: Set<String> = [operation.id]
        if included {
            var pending = operation.dependsOn ?? []
            while let id = pending.popLast() {
                guard let dependency = operations.first(where: { $0.id == id && $0.kind == "mkdir" }),
                      affected.insert(id).inserted else { continue }
                pending.append(contentsOf: dependency.dependsOn ?? [])
            }
        } else if operation.kind == "mkdir" {
            for item in operations where !(item.dependsOn ?? []).allSatisfy({ !affected.contains($0) }) {
                affected.insert(item.id)
            }
        }
        updateVisibleSelection(included ? affected : [], visible: operations.filter { affected.contains($0.id) })
    }

    public func updateVisibleSelection(_ ids: Set<String>, visible: [Operation]) {
        let visibleIDs = Set(visible.map(\.id))
        let selectedVisible = ids.intersection(visibleIDs)
        if allChangesSelected {
            for operation in visible {
                if selectedVisible.contains(operation.id) {
                    excludedOperationIDs.remove(operation.id)
                    excludedOperationBytes.removeValue(forKey: operation.id)
                } else {
                    excludedOperationIDs.insert(operation.id)
                    excludedOperationBytes[operation.id] = operation.size
                }
            }
        } else {
            selectedOperationIDs.subtract(visibleIDs)
            selectedOperationIDs.formUnion(selectedVisible)
        }
        refreshSelectionTotals()
    }

    public func applySelected() async {
        guard canApply, let plan = activePlan else { return }
        let requestGeneration = generation
        let selection = selectionPayload()
        state = .validating
        progress = ProgressSnapshot(stage: "Validation", message: "Checking the selected changes…")
        do {
            let validation: SelectionValidation = try await requestValue("validate", params: [
                "plan_id": .string(plan.id), "selection": .object(selection),
            ]) { [weak self] response in
                guard let self, self.generation == requestGeneration else { return }
                self.captureProgress(response)
            }
            guard generation == requestGeneration else { return }
            if validation.valid == false || !(validation.conflicts ?? []).isEmpty {
                state = .reviewing
                progress = nil
                let conflicts = (validation.conflicts ?? []).count
                statusMessage = conflicts > 0 ? "Some changes conflict. Adjust your selection or preview again." : "The selection needs changes before it can be applied."
                return
            }
            state = .applying
            progress = ProgressSnapshot(stage: "Applying", message: "Applying the reviewed changes…")
            let transaction: TransactionRecord = try await requestValue("apply", params: [
                "plan_id": .string(plan.id),
                "selection": .object(selection),
                "idempotency_key": .string(UUID().uuidString.lowercased()),
            ]) { [weak self] response in
                guard let self, self.generation == requestGeneration else { return }
                self.captureProgress(response)
            }
            guard generation == requestGeneration else { return }
            lastTransaction = transaction
            state = transaction.status == "needs_attention" ? .recoveryRequired("The transaction needs attention.") : .completed
            statusMessage = transaction.status == "needs_attention" ? "Open History to recover interrupted changes." : ""
            progress = nil
            selectedOperationIDs.removeAll()
            allChangesSelected = false
            excludedOperationIDs.removeAll()
            excludedOperationBytes.removeAll()
            refreshSelectionTotals()
            await loadHistory()
            if transaction.status == "needs_attention" { await inspectRecovery() }
        } catch {
            guard generation == requestGeneration else { return }
            progress = nil
            activeJobID = nil
            if state == .applying {
                state = .recoveryRequired(error.localizedDescription)
                statusMessage = "The apply outcome needs checking. Inspect recovery before retrying. \(error.localizedDescription)"
                await inspectRecovery()
            } else {
                state = .reviewing
                statusMessage = error.localizedDescription
            }
        }
    }

    public func cancelCurrentJob() async {
        guard isBusy || activeRequestID != nil else { return }
        guard let requestID = activeRequestID else {
            cancelWhenRequestAvailable = true
            statusMessage = "Cancellation will be sent as soon as the engine request is ready…"
            return
        }
        statusMessage = "Requesting cancellation at a safe point…"
        do {
            if let client = transport as? EngineClient {
                try await client.cancel(jobID: activeJobID, requestID: activeJobID == nil ? requestID : nil)
            } else {
                var params: [String: JSONValue] = ["request_id": .string(requestID)]
                if let activeJobID { params["job_id"] = .string(activeJobID) }
                let request = try await transport.request("cancel", params: params)
                for try await response in request.events where response.isTerminal { break }
            }
        } catch {
            statusMessage = "Could not request cancellation: \(error.localizedDescription)"
        }
    }

    public func waitForSafeStop(timeoutSeconds: TimeInterval = 30) async -> Bool {
        let deadline = Date().addingTimeInterval(max(0, timeoutSeconds))
        while state.isBusy || activeRequestID != nil {
            if Date() >= deadline { return false }
            try? await Task.sleep(nanoseconds: 100_000_000)
        }
        return true
    }

    public func shutdownEngine(gracefulTimeout: TimeInterval = 10) async {
        guard let client = transport as? EngineClient else { return }
        await client.shutdown(gracefulTimeout: gracefulTimeout)
    }

    public func loadHistory() async {
        historyCursorHistory = []
        historyCursor = 0
        await fetchHistory(cursor: 0)
    }

    public func loadNextHistoryPage() async {
        guard let cursor = historyNextCursor else { return }
        historyCursorHistory.append(historyCursor)
        historyCanGoBack = true
        await fetchHistory(cursor: cursor)
    }

    public func loadPreviousHistoryPage() async {
        guard let cursor = historyCursorHistory.popLast() else { return }
        await fetchHistory(cursor: cursor)
    }

    private func resetDuplicateReview(for plan: Plan, preserveKeepers: Bool) {
        duplicateGroups = plan.duplicateGroups ?? []
        duplicateGroupTotal = max(plan.duplicateGroupCount ?? duplicateGroups.count, duplicateGroups.count)
        duplicateGroupCursor = 0
        duplicateGroupCursorHistory = []
        duplicateGroupCanGoBack = false
        duplicateGroupNextCursor = duplicateGroups.count < duplicateGroupTotal ? duplicateGroups.count : nil
        duplicateMemberPages = [:]
        duplicateMemberCursorHistory = [:]
        if !preserveKeepers { duplicateKeepers = [:] }
        for group in duplicateGroups {
            if duplicateKeepers[group.id] == nil { duplicateKeepers[group.id] = group.keeper }
            let total = max(group.memberCount ?? group.members.count, group.members.count)
            let next = group.members.count < total ? group.members.count : nil
            duplicateMemberPages[group.id] = DuplicateMemberViewPage(
                members: group.members, cursor: 0, total: total,
                nextCursor: next, canGoBack: false
            )
        }
    }

    private func fetchDuplicateGroups(planID: String, cursor: Int) async {
        guard !isLoadingDuplicateDetails else { return }
        let requestGeneration = generation
        isLoadingDuplicateDetails = true
        progress = ProgressSnapshot(stage: "Duplicate review", message: "Loading duplicate groups…")
        defer {
            isLoadingDuplicateDetails = false
            progress = nil
        }
        do {
            let page: DuplicateGroupsPage = try await requestValue("duplicate_groups", params: [
                "plan_id": .string(planID), "cursor": .int(cursor), "limit": .int(25),
            ])
            guard generation == requestGeneration, activePlan?.id == planID else { return }
            let total = page.total ?? (cursor + page.groups.count)
            guard total >= 0 else { throw EngineProtocolError.malformedFrame("duplicate group total was negative") }
            let next = try usableCursor(page.nextCursor ?? (cursor + page.groups.count < total ? cursor + page.groups.count : nil), total: total)
            if page.groups.isEmpty && next != nil { throw EngineProtocolError.malformedFrame("duplicate group page was empty before reaching the total") }
            if let next, next <= cursor { throw EngineProtocolError.malformedFrame("duplicate group pagination did not advance") }
            duplicateGroups = page.groups
            duplicateGroupTotal = total
            duplicateGroupCursor = cursor
            duplicateGroupCanGoBack = !duplicateGroupCursorHistory.isEmpty
            duplicateGroupNextCursor = next
            for group in page.groups {
                if duplicateKeepers[group.id] == nil { duplicateKeepers[group.id] = group.keeper }
                if duplicateMemberPages[group.id] == nil {
                    let membersTotal = max(group.memberCount ?? group.members.count, group.members.count)
                    duplicateMemberPages[group.id] = DuplicateMemberViewPage(
                        members: group.members, cursor: 0, total: membersTotal,
                        nextCursor: group.members.count < membersTotal ? group.members.count : nil,
                        canGoBack: false
                    )
                }
            }
        } catch { statusMessage = error.localizedDescription }
    }

    private func fetchDuplicateMembers(groupID: String, cursor: Int) async {
        guard let plan = activePlan else { return }
        guard !isLoadingDuplicateDetails else { return }
        let requestGeneration = generation
        isLoadingDuplicateDetails = true
        progress = ProgressSnapshot(stage: "Duplicate review", message: "Loading file copies…")
        defer {
            isLoadingDuplicateDetails = false
            progress = nil
        }
        do {
            let page: DuplicateMembersPage = try await requestValue("duplicate_members", params: [
                "plan_id": .string(plan.id), "group_id": .string(groupID),
                "cursor": .int(cursor), "limit": .int(100),
            ])
            guard generation == requestGeneration, activePlan?.id == plan.id else { return }
            let total = page.total ?? (cursor + page.members.count)
            guard total >= 0 else { throw EngineProtocolError.malformedFrame("duplicate member total was negative") }
            let next = try usableCursor(page.nextCursor ?? (cursor + page.members.count < total ? cursor + page.members.count : nil), total: total)
            if page.members.isEmpty && next != nil { throw EngineProtocolError.malformedFrame("duplicate member page was empty before reaching the total") }
            if let next, next <= cursor { throw EngineProtocolError.malformedFrame("duplicate member pagination did not advance") }
            let canGoBack = !(duplicateMemberCursorHistory[groupID] ?? []).isEmpty
            duplicateMemberPages[groupID] = DuplicateMemberViewPage(
                members: page.members, cursor: cursor, total: total,
                nextCursor: next, canGoBack: canGoBack
            )
            if duplicateKeepers[groupID] == nil { duplicateKeepers[groupID] = page.keeper }
        } catch { statusMessage = error.localizedDescription }
    }

    private func fetchHistory(cursor: Int) async {
        guard let rootURL else { statusMessage = "Choose a folder to view its history."; return }
        do {
            let value: TransactionList = try await requestValue("history", params: [
                "root": .string(rootURL.path),
                "cursor": .int(cursor),
                "limit": .int(25),
            ])
            guard self.rootURL == rootURL else { return }
            historyRecords = value.transactions
            historyCursor = cursor
            historyCanGoBack = !historyCursorHistory.isEmpty
            historyTotal = value.total ?? historyRecords.count
            historyNextCursor = try usableCursor(value.nextCursor ?? (cursor + value.transactions.count < historyTotal ? cursor + value.transactions.count : nil), total: historyTotal)
            if let selectedID = selectedTransaction?.id,
               let updated = historyRecords.first(where: { $0.id == selectedID }) {
                selectedTransaction = updated
            } else if selectedTransaction == nil {
                selectedTransaction = value.transactions.first
                if let selectedTransaction { await loadTransactionOperations(for: selectedTransaction, cursor: 0) }
            }
        } catch { statusMessage = error.localizedDescription }
    }

    public func selectHistoryRecord(_ record: TransactionRecord) async {
        selectedTransaction = record
        selectedTransactionOperations = []
        selectedTransactionOperationTotal = record.operationCount ?? record.operations?.count ?? 0
        selectedTransactionOperationNextCursor = nil
        selectedTransactionOperationCanGoBack = false
        transactionOperationCursorHistory = []
        transactionOperationCursor = 0
        if let existing = record.operations, !existing.isEmpty {
            selectedTransactionOperations = Array(existing.prefix(100))
            selectedTransactionOperationTotal = record.operationCount ?? existing.count
            selectedTransactionOperationNextCursor = existing.count < selectedTransactionOperationTotal ? existing.count : nil
        } else if selectedTransactionOperationTotal > 0 {
            await loadTransactionOperations(for: record, cursor: 0)
        }
    }

    public func loadMoreTransactionOperations() async {
        guard let record = selectedTransaction, let cursor = selectedTransactionOperationNextCursor else { return }
        transactionOperationCursorHistory.append(transactionOperationCursor)
        await loadTransactionOperations(for: record, cursor: cursor)
    }

    public func loadPreviousTransactionOperations() async {
        guard let record = selectedTransaction, let cursor = transactionOperationCursorHistory.popLast() else { return }
        await loadTransactionOperations(for: record, cursor: cursor)
    }

    private func loadTransactionOperations(for record: TransactionRecord, cursor: Int) async {
        guard let rootURL else { return }
        do {
            let page: OperationPage = try await requestValue("transaction_operations", params: [
                "root": .string(rootURL.path),
                "transaction_id": .string(record.id),
                "cursor": .int(cursor),
                "limit": .int(100),
            ])
            guard self.rootURL == rootURL, selectedTransaction?.id == record.id else { return }
            selectedTransactionOperations = page.operations
            transactionOperationCursor = cursor
            selectedTransactionOperationCanGoBack = !transactionOperationCursorHistory.isEmpty
            selectedTransactionOperationTotal = page.total ?? selectedTransactionOperationTotal
            let candidate = page.nextCursor ?? (cursor + page.operations.count < selectedTransactionOperationTotal ? cursor + page.operations.count : nil)
            selectedTransactionOperationNextCursor = try usableCursor(candidate, total: selectedTransactionOperationTotal)
            if page.operations.isEmpty, selectedTransactionOperationNextCursor != nil {
                throw EngineProtocolError.malformedFrame("transaction operations page was empty before reaching the total")
            }
        } catch { statusMessage = error.localizedDescription }
    }

    public func inspectRecovery() async {
        guard let rootURL else { return }
        do {
            let value: TransactionList = try await requestValue("inspect", params: ["root": .string(rootURL.path)])
            guard self.rootURL == rootURL else { return }
            recoveryRecords = value.transactions.filter { ["needs_attention", "prepared", "staging", "placing", "rolling_back"].contains($0.status) }
            if !recoveryRecords.isEmpty {
                state = .recoveryRequired("An interrupted transaction needs inspection.")
            } else if case .recoveryRequired = state {
                state = .ready
            }
        } catch { statusMessage = error.localizedDescription }
    }

    public func recover() async {
        guard let rootURL else { return }
        state = .validating
        statusMessage = "Checking the transaction journal…"
        do {
            let _: TransactionList = try await requestValue("recover", params: ["root": .string(rootURL.path)]) { [weak self] response in
                self?.captureProgress(response)
            }
            progress = nil
            await inspectRecovery()
            if state != .recoveryRequired("An interrupted transaction needs inspection.") {
                state = .ready
                statusMessage = "Recovery completed. Review the transaction history."
            }
        } catch {
            progress = nil
            state = .recoveryRequired(error.localizedDescription)
            statusMessage = "Recovery stopped: \(error.localizedDescription)"
            await inspectRecovery()
        }
    }

    public func previewUndo(_ record: TransactionRecord) async {
        guard record.canUndo else { return }
        guard let rootURL else { return }
        state = .analyzing
        progress = ProgressSnapshot(stage: "Undo preview", message: "Checking original locations…")
        do {
            let plan: Plan = try await requestValue("undo_plan", params: [
                "root": .string(rootURL.path), "transaction_id": .string(record.id),
            ]) { [weak self] response in self?.captureProgress(response) }
            guard self.rootURL == rootURL else { return }
            clearPlan()
            activePlan = plan
            mode = .rules
            generation += 1
            cursorHistory = []
            currentCursor = 0
            operationTotal = plan.operationCount ?? plan.operations?.count ?? 0
            operations = Array((plan.operations ?? []).prefix(AppStorageSettings.operationPageSize))
            recordSelectedOperationDetails(operations)
            nextCursor = try usableCursor(plan.nextCursor ?? (operations.count < operationTotal ? operations.count : nil), total: operationTotal)
            selectAllChanges()
            progress = nil
            state = .reviewing
            page = .workspace
            statusMessage = ""
        } catch {
            progress = nil
            state = .failed(error.localizedDescription)
            statusMessage = error.localizedDescription
        }
    }

    public func loadRules(discardChanges: Bool = false) async {
        await loadRules(scope: ruleEditingScope, discardChanges: discardChanges)
    }

    public func openRules(_ scope: RuleEditingScope) async {
        guard !isSavingRules else { statusMessage = "Wait for rules to finish saving."; return }
        page = .rules
        guard !isLoadingRules else { return }
        guard scope == ruleEditingScope || !hasUnsavedRules else {
            statusMessage = "Save or discard your rule changes before switching rule scopes."
            return
        }
        if scope == ruleEditingScope, configDocument != nil { return }
        await loadRules(scope: scope, discardChanges: false)
    }

    public func selectRulesScope(_ scope: RuleEditingScope) async {
        guard scope != ruleEditingScope else { return }
        await openRules(scope)
    }

    private var globalRequestRoot: URL { FileManager.default.homeDirectoryForCurrentUser }

    private func loadRules(scope: RuleEditingScope, discardChanges: Bool) async {
        guard !isLoadingRules, !isSavingRules else { return }
        guard discardChanges || !hasUnsavedRules else {
            statusMessage = "Save or discard your rule changes before switching or reloading rules."
            return
        }
        let folder = rootURL
        if scope == .folder, folder == nil {
            if ruleEditingScope != scope { clearRulesEditor() }
            statusMessage = "Choose a folder to load its rules."
            return
        }
        if scope != ruleEditingScope {
            clearRulesEditor()
            ruleEditingScope = scope
        }
        let loadID = UUID()
        rulesLoadID = loadID
        let originalText = configText
        isLoadingRules = true
        defer { if rulesLoadID == loadID { isLoadingRules = false } }
        do {
            let effective: ConfigDocument
            let editing: ConfigDocument
            let newTarget: Bool
            if scope == .global {
                do {
                    let global: ConfigDocument = try await requestValue("config", params: [
                        "root": .string(globalRequestRoot.path), "path": .string(globalRulesURL.path),
                    ])
                    effective = global
                    editing = global
                    newTarget = false
                } catch EngineProtocolError.requestFailed("file_unavailable", _) {
                    let defaults: ConfigDocument = try await requestValue("default_config", params: [:])
                    effective = defaults
                    // An empty revision protects a global file created since the editor opened.
                    editing = ConfigDocument(text: defaults.text, revision: "", path: globalRulesURL.path,
                                             source: nil, valid: nil, errors: nil, warnings: defaults.warnings)
                    newTarget = true
                }
            } else if let folder {
                let document: ConfigDocument = try await requestValue("config", params: ["root": .string(folder.path)])
                effective = document
                editing = document
                newTarget = ruleSource(for: document, root: folder) != .folder
            } else {
                return
            }
            guard rulesLoadID == loadID, self.rootURL == folder else { return }
            guard configText == originalText else {
                statusMessage = "Rules changed while loading. Your edits have been kept."
                return
            }
            effectiveConfigDocument = effective
            ruleEditingScope = scope
            isNewRulesTarget = newTarget
            configDocument = editing
            configText = editing.text
            configValidation = editing
            statusMessage = ""
        } catch {
            if rulesLoadID == loadID { statusMessage = error.localizedDescription }
        }
    }

    private func ruleSource(for document: ConfigDocument, root: URL) -> EffectiveRuleSource {
        guard let path = document.path, !path.isEmpty else { return .defaults }
        let location = URL(fileURLWithPath: path).standardizedFileURL
        let project = root.resolvingSymlinksInPath().appendingPathComponent(".sorta/config").standardizedFileURL
        if location == project { return .folder }
        if location == globalRulesURL { return .global }
        return .other
    }

    public func validateRules() async {
        let draft = configText
        do {
            let document: ConfigDocument = try await requestValue("validate_config", params: ["text": .string(draft)])
            guard configText == draft else { return }
            configValidation = document
            statusMessage = document.valid == false ? "The rules have validation errors." : "Rules are valid."
        } catch { statusMessage = error.localizedDescription }
    }

    public func saveRules() async {
        guard let configDocument else { statusMessage = "Load the current rules before saving."; return }
        let scope = ruleEditingScope
        guard let rootURL = scope == .global ? globalRequestRoot : rootURL else {
            statusMessage = "Choose a folder before saving its rules."
            return
        }
        guard canSaveRules else { return }
        let revision = isNewRulesTarget ? "" : configDocument.revision
        guard isNewRulesTarget || !revision.isEmpty else {
            statusMessage = "The rules have no revision. Reload them before saving."
            return
        }
        isSavingRules = true
        defer { isSavingRules = false }
        let draft = configText
        do {
            let checked: ConfigDocument = try await requestValue("validate_config", params: ["text": .string(draft)])
            guard draft == configText else { return }
            configValidation = checked
            if checked.valid == false {
                statusMessage = "Rules were not saved because validation found errors."
                return
            }
            let params: [String: JSONValue] = [
                "root": .string(rootURL.path),
                "text": .string(draft),
                "revision": .string(revision),
                "path": .string(scope == .folder ? ".sorta/config" : globalRulesURL.path),
            ]
            let saved: ConfigDocument = try await requestValue("save_config", params: params)
            self.configDocument = saved
            if configText == draft { configText = saved.text }
            isNewRulesTarget = false
            configValidation = saved
            effectiveConfigDocument = saved
            if activePlan != nil { closePreview() }
            statusMessage = "Rules saved."
            if scope == .global { return }
            do {
                let effective: ConfigDocument = try await requestValue("config", params: ["root": .string(rootURL.path)])
                effectiveConfigDocument = effective
            } catch {
                statusMessage = "Rules saved. Couldn’t refresh the effective rules: \(error.localizedDescription)"
            }
        } catch {
            statusMessage = "Rules were not saved: \(error.localizedDescription)"
        }
    }

    public func saveAPIKey(_ value: String) async {
        do {
            if value.isEmpty { try await credentials.delete(); apiKeyConfigured = false }
            else { try await credentials.write(value); apiKeyConfigured = true }
            statusMessage = value.isEmpty ? "API key removed from Keychain." : "API key saved to macOS Keychain."
        } catch { statusMessage = error.localizedDescription }
    }

    private func loadPage(cursor: Int, generation requestGeneration: Int) async throws {
        guard let plan = activePlan else { return }
        state = .reviewing
        let page: OperationPage = try await requestValue("operations", params: [
            "plan_id": .string(plan.id),
            "cursor": .int(cursor),
            "limit": .int(AppStorageSettings.operationPageSize),
        ]) { [weak self] response in
            guard let self, self.generation == requestGeneration else { return }
            self.captureProgress(response)
        }
        guard generation == requestGeneration else { return }
        currentCursor = cursor
        operations = page.operations
        recordSelectedOperationDetails(page.operations)
        operationTotal = page.total ?? operationTotal
        let candidateCursor = page.nextCursor ?? (cursor + page.operations.count < operationTotal ? cursor + page.operations.count : nil)
        nextCursor = try usableCursor(candidateCursor, total: operationTotal)
        if page.operations.isEmpty, nextCursor != nil {
            throw EngineProtocolError.malformedFrame("operations page was empty before reaching the total")
        }
        if let nextCursor, nextCursor <= cursor {
            throw EngineProtocolError.malformedFrame("operations pagination did not advance")
        }
        canGoBack = !cursorHistory.isEmpty
        refreshSelectionTotals()
    }

    private func requestValue<T: Decodable>(
        _ method: String,
        params: [String: JSONValue],
        onEvent: (@MainActor (EngineResponse) -> Void)? = nil
    ) async throws -> T {
        let request = try await transport.request(method, params: params)
        let requestID = request.requestID
        if method != "hello" {
            activeJobID = nil
            activeRequestID = requestID
            if cancelWhenRequestAvailable {
                cancelWhenRequestAvailable = false
                await cancelCurrentJob()
            }
        }
        defer {
            if activeRequestID == requestID {
                activeRequestID = nil
                activeJobID = nil
            }
        }
        var result: T?
        var sawTerminal = false
        for try await response in request.events {
            guard response.requestID == requestID else { continue }
            if let jobID = response.jobID { activeJobID = jobID }
            onEvent?(response)
            switch response.event {
            case "failed":
                let info = response.error
                throw EngineProtocolError.requestFailed(info?.code ?? "engine_error", info?.message ?? response.message ?? "The engine rejected the request.")
            case "cancelled":
                throw EngineProtocolError.invalidState(response.message ?? "The engine cancelled the operation after reaching a safe point.")
            case "completed":
                result = try response.decodeResult(T.self)
                sawTerminal = true
            default:
                break
            }
            if sawTerminal { break }
        }
        activeJobID = nil
        guard let result else { throw EngineProtocolError.helperExited("The request stream ended without a completed result.") }
        return result
    }

    private func captureProgress(_ response: EngineResponse) {
        if let jobID = response.jobID { activeJobID = jobID }
        guard response.event == "progress" || response.stage != nil else { return }
        let stage = response.stage ?? response.event.capitalized
        progress = ProgressSnapshot(stage: stage, completed: response.completed, total: response.total, filesSeen: response.filesSeen, message: response.message)
        if state == .applying && stage.lowercased().contains("rollback") { state = .rollingBack }
    }

    private func clearPlan(keepKeepers: Bool = false) {
        activePlan = nil
        duplicatePlanNeedsRebuild = false
        operations = []
        operationTotal = 0
        currentCursor = 0
        nextCursor = nil
        canGoBack = false
        cursorHistory = []
        selectedOperationIDs.removeAll()
        allChangesSelected = false
        excludedOperationIDs.removeAll()
        excludedOperationBytes.removeAll()
        selectedOperationCache.removeAll()
        selectedCount = 0
        selectedBytes = 0
        if !keepKeepers { duplicateKeepers = [:] }
        duplicateGroups = []
        duplicateGroupTotal = 0
        duplicateGroupNextCursor = nil
        duplicateGroupCanGoBack = false
        duplicateGroupCursor = 0
        duplicateGroupCursorHistory = []
        duplicateMemberPages = [:]
        duplicateMemberCursorHistory = [:]
        progress = nil
        activeJobID = nil
    }

    private func finishObsoleteRequestIfNeeded(root: URL) {
        guard activeRequestID == nil, state.isBusy else { return }
        state = connectedEngine == nil ? .disconnected : .ready
        statusMessage = ""
    }

    private func recordSelectedOperationDetails(_ values: [Operation]) {
        for operation in values {
            if selectedOperationIDs.contains(operation.id) {
                selectedOperationCache[operation.id] = operation
            }
            if excludedOperationIDs.contains(operation.id) {
                excludedOperationBytes[operation.id] = operation.size
            }
        }
    }

    private func refreshSelectionTotals() {
        recordSelectedOperationDetails(operations)
        if allChangesSelected {
            let totalCount = max(0, operationTotal)
            selectedCount = totalCount - min(totalCount, excludedOperationIDs.count)
            if let totalBytes = activePlan?.totalBytes {
                let excludedBytes = excludedOperationBytes.values.reduce(Int64(0)) { total, bytes in
                    let (sum, overflow) = total.addingReportingOverflow(max(0, bytes))
                    return overflow ? Int64.max : sum
                }
                let safeTotal = max(0, totalBytes)
                selectedBytes = safeTotal - min(safeTotal, excludedBytes)
            } else {
                selectedBytes = 0
            }
        } else {
            selectedCount = selectedOperationIDs.count
            selectedBytes = selectedOperationIDs.reduce(into: Int64(0)) { total, id in
                if let operation = selectedOperationCache[id] {
                    let (sum, overflow) = total.addingReportingOverflow(max(0, operation.size))
                    total = overflow ? Int64.max : sum
                }
            }
        }
    }

    private func selectionPayload() -> [String: JSONValue] {
        if allChangesSelected {
            return ["all": .bool(true), "exclude": .strings(excludedOperationIDs.sorted())]
        }
        return ["include": .strings(selectedOperationIDs.sorted())]
    }

    private func usableCursor(_ cursor: Int?, total: Int) throws -> Int? {
        guard let cursor else { return nil }
        guard cursor >= 0 else { throw EngineProtocolError.malformedFrame("operations next_cursor was negative") }
        return cursor < total ? cursor : nil
    }
}
