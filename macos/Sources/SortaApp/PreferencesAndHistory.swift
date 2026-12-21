import AppKit
import SortaKit
import SwiftUI

struct HistoryScreen: View {
    @ObservedObject var model: WorkspaceModel
    @State private var isLoading = false
    @State private var isRecovering = false
    @State private var showRecoveryConfirmation = false

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            HStack(alignment: .top, spacing: 16) {
                VStack(alignment: .leading, spacing: 5) {
                    Text("History")
                        .font(.largeTitle.weight(.semibold))
                    Text(model.rootURL.map { "Changes in \($0.lastPathComponent)" } ?? "Review changes made by Sorta.")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                if model.rootURL != nil {
                    Button {
                        Task { await refresh() }
                    } label: {
                        Label("Refresh", systemImage: "arrow.clockwise")
                    }
                    .disabled(isLoading || isRecovering || model.isBusy)
                }
            }

            if model.rootURL == nil {
                ContentUnavailableView {
                    Label("Choose a folder", systemImage: "folder")
                } description: {
                    Text("Select a folder in the workspace to see its changes.")
                } actions: {
                    Button("Organize Files") { model.page = .workspace }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                if !model.recoveryRecords.isEmpty {
                    recoveryPanel
                }

                if model.historyRecords.isEmpty && model.recoveryRecords.isEmpty && !isLoading {
                    ContentUnavailableView {
                        Label("No changes yet", systemImage: "clock.arrow.circlepath")
                    } description: {
                        Text("Changes you apply to this folder will appear here.")
                    } actions: {
                        Button("Organize Files") { model.page = .workspace }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    HStack(alignment: .top, spacing: 16) {
                        historyList
                        historyDetail
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .task(id: model.rootURL?.path) {
            if model.rootURL != nil { await refresh() }
        }
        .confirmationDialog("Recover interrupted changes?", isPresented: $showRecoveryConfirmation, titleVisibility: .visible) {
            Button("Recover Changes") {
                isRecovering = true
                Task {
                    await model.recover()
                    await model.loadHistory()
                    isRecovering = false
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Sorta will try to restore affected files to their original locations without overwriting other files.")
        }
    }

    private var recoveryPanel: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label("Interrupted changes need attention", systemImage: "exclamationmark.triangle.fill")
                .font(.headline)
                .foregroundStyle(.orange)
            Text("Inspect the affected files before trying to restore them.")
                .font(.callout)
                .foregroundStyle(.secondary)
            ForEach(model.recoveryRecords) { record in
                HStack {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(historyStatus(record))
                        Text(historyDate(record.createdAt))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button("Inspect Files") {
                        Task { await model.selectHistoryRecord(record) }
                    }
                    .disabled(model.isBusy || isRecovering)
                }
            }
            Button("Recover Changes…") { showRecoveryConfirmation = true }
                .disabled(model.isBusy || isRecovering)
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.orange.opacity(0.09), in: RoundedRectangle(cornerRadius: 10))
    }

    private var historyList: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Changes")
                    .font(.headline)
                Spacer()
                Text("\(model.historyTotal)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            if model.historyRecords.isEmpty {
                Text("No saved changes")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .padding(.vertical, 12)
                Spacer()
            } else {
                List(selection: Binding(
                    get: { model.selectedTransaction?.id },
                    set: { id in
                        guard let record = model.historyRecords.first(where: { $0.id == id }) else { return }
                        Task { await model.selectHistoryRecord(record) }
                    }
                )) {
                    ForEach(model.historyRecords) { record in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(historyStatus(record))
                                .font(.callout.weight(.medium))
                            Text(historyDate(record.createdAt))
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            Text("\(record.operationCount ?? record.operations?.count ?? 0) changes")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        .tag(record.id)
                        .padding(.vertical, 4)
                    }
                }
                .listStyle(.inset)
                .disabled(isLoading || isRecovering)
                .accessibilityLabel("Change history")
            }
            if model.historyCanGoBack || model.historyNextCursor != nil {
                HStack {
                    Button("Previous") { Task { await moveHistoryPage(forward: false) } }
                        .disabled(!model.historyCanGoBack || isLoading || isRecovering)
                    Spacer()
                    Button("Next") { Task { await moveHistoryPage(forward: true) } }
                        .disabled(model.historyNextCursor == nil || isLoading || isRecovering)
                }
            }
        }
        .frame(minWidth: 190, idealWidth: 240, maxWidth: 280, maxHeight: .infinity, alignment: .topLeading)
    }

    @ViewBuilder
    private var historyDetail: some View {
        if let record = model.selectedTransaction {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    HStack(alignment: .top, spacing: 12) {
                        Label(historyStatus(record), systemImage: historySymbol(record))
                            .font(.title3.weight(.semibold))
                        Spacer()
                        if record.canUndo {
                            Button("Preview Undo…", systemImage: "arrow.uturn.backward") {
                                Task { await model.previewUndo(record) }
                            }
                            .buttonStyle(.borderedProminent)
                            .disabled(model.isBusy || isRecovering)
                        }
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        LabeledContent("Folder") {
                            Text(record.root)
                                .lineLimit(2)
                                .truncationMode(.middle)
                                .textSelection(.enabled)
                        }
                        LabeledContent("Date", value: historyDate(record.createdAt))
                        LabeledContent("Changes", value: "\(record.operationCount ?? record.operations?.count ?? 0)")
                        Button("Show in Finder", systemImage: "folder") {
                            NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: record.root)])
                        }
                    }
                    .font(.callout)
                    if let warnings = record.warnings, !warnings.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            Label("Warnings", systemImage: "exclamationmark.triangle")
                                .font(.callout.weight(.semibold))
                                .foregroundStyle(.orange)
                            ForEach(Array(warnings.enumerated()), id: \.offset) { _, warning in
                                Text(warning)
                                    .font(.callout)
                                    .foregroundStyle(.secondary)
                                    .textSelection(.enabled)
                            }
                        }
                        .padding(12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(.orange.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
                    }
                    Divider()
                    Text("Affected Files")
                        .font(.headline)
                    if model.selectedTransactionOperations.isEmpty {
                        Text("No file details are available for this change.")
                            .font(.callout)
                            .foregroundStyle(.secondary)
                    } else {
                        LazyVStack(alignment: .leading, spacing: 10) {
                            ForEach(model.selectedTransactionOperations) { operation in
                                HistoryOperationRow(operation: operation)
                                Divider()
                            }
                        }
                    }
                    if model.selectedTransactionOperationCanGoBack || model.selectedTransactionOperationNextCursor != nil {
                        HStack {
                            Button("Previous") { Task { await model.loadPreviousTransactionOperations() } }
                                .disabled(!model.selectedTransactionOperationCanGoBack)
                            Spacer()
                            Text("\(model.selectedTransactionOperations.count) shown · \(model.selectedTransactionOperationTotal) total")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            Spacer()
                            Button("Next") { Task { await model.loadMoreTransactionOperations() } }
                                .disabled(model.selectedTransactionOperationNextCursor == nil)
                        }
                    }
                }
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .topLeading)
            }
            .background(.quaternary.opacity(0.22), in: RoundedRectangle(cornerRadius: 10))
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            ContentUnavailableView("Select a change", systemImage: "clock", description: Text("Choose an entry to inspect its files."))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    @MainActor
    private func refresh() async {
        guard !isLoading, model.rootURL != nil else { return }
        isLoading = true
        defer { isLoading = false }
        await model.loadHistory()
        await model.inspectRecovery()
        await selectVisibleHistoryIfNeeded()
    }

    @MainActor
    private func moveHistoryPage(forward: Bool) async {
        guard !isLoading else { return }
        isLoading = true
        defer { isLoading = false }
        if forward { await model.loadNextHistoryPage() }
        else { await model.loadPreviousHistoryPage() }
        await selectVisibleHistoryIfNeeded()
    }

    @MainActor
    private func selectVisibleHistoryIfNeeded() async {
        guard let first = model.historyRecords.first else { return }
        if !model.historyRecords.contains(where: { $0.id == model.selectedTransaction?.id }) {
            await model.selectHistoryRecord(first)
        }
    }

    private func historyStatus(_ record: TransactionRecord) -> String {
        if record.isUndone == true { return "Undone" }
        switch record.status {
        case "committed": return record.undoOf == nil ? "Applied" : "Undo completed"
        case "committed_with_warning", "committed_with_cleanup_warning": return "Applied with warnings"
        case "rolled_back": return "Rolled back"
        case "recovered": return "Recovered"
        case "needs_attention": return "Needs attention"
        case "prepared", "staging", "placing", "rolling_back": return "Interrupted"
        default: return record.displayStatus
        }
    }

    private func historySymbol(_ record: TransactionRecord) -> String {
        if record.isUndone == true { return "arrow.uturn.backward.circle" }
        switch record.status {
        case "committed": return "checkmark.circle"
        case "needs_attention", "committed_with_warning", "committed_with_cleanup_warning":
            return "exclamationmark.triangle"
        case "recovered", "rolled_back": return "arrow.uturn.backward.circle"
        default: return "clock"
        }
    }

    private func historyDate(_ value: String?) -> String {
        guard let value, !value.isEmpty else { return "Date unavailable" }
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        var date = formatter.date(from: value)
        if date == nil {
            formatter.formatOptions = [.withInternetDateTime]
            date = formatter.date(from: value)
        }
        return date?.formatted(date: .abbreviated, time: .shortened) ?? value
    }
}

private struct HistoryOperationRow: View {
    let operation: SortaKit.Operation

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(operation.displayAction)
                .font(.callout.weight(.medium))
            if !operation.source.isEmpty {
                pathLine("From", path: operation.source)
            }
            if !operation.destination.isEmpty {
                pathLine("To", path: operation.destination)
            }
        }
        .padding(.vertical, 3)
    }

    private func pathLine(_ title: String, path: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(title)
                .font(.caption.weight(.medium))
                .foregroundStyle(.secondary)
                .frame(width: 32, alignment: .leading)
            Text(path)
                .font(.caption)
                .foregroundStyle(.secondary)
                .textSelection(.enabled)
        }
    }
}

struct SettingsScreen: View {
    private enum Field: Hashable {
        case baseURL, model, apiKey
    }

    @ObservedObject var model: WorkspaceModel
    @ObservedObject private var bookmarks: FolderBookmarkStore
    @State private var keyEntry = ""
    @State private var keyFeedback: String?
    @State private var isSavingKey = false
    @State private var savedFoldersExpanded = false
    @State private var showKeyRemoval = false
    @State private var folderToRemove: SavedFolder?
    @FocusState private var focusedField: Field?

    init(model: WorkspaceModel) {
        self.model = model
        _bookmarks = ObservedObject(wrappedValue: model.bookmarks)
    }

    var body: some View {
        Form {
            Section {
                TextField("Base URL", text: $model.baseURL)
                    .textContentType(.URL)
                    .focused($focusedField, equals: .baseURL)
                    .accessibilityLabel("AI provider base URL")
                TextField("Model", text: $model.modelName)
                    .focused($focusedField, equals: .model)
                    .accessibilityLabel("AI model name")
                SecureField("API key", text: $keyEntry, prompt: Text("Enter API key"))
                    .textContentType(.password)
                    .focused($focusedField, equals: .apiKey)
                    .accessibilityLabel("AI provider API key")
                HStack {
                    Label(model.apiKeyConfigured ? "Key saved in Keychain" : "No key saved",
                          systemImage: model.apiKeyConfigured ? "key.fill" : "key")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    if model.apiKeyConfigured {
                        Button("Remove") { showKeyRemoval = true }
                            .disabled(isSavingKey)
                    }
                    Button("Save Key") {
                        let key = keyEntry
                        Task { await updateKey(key) }
                    }
                    .disabled(isSavingKey || keyEntry.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
                if let keyFeedback, !keyFeedback.isEmpty {
                    Text(keyFeedback)
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
            } header: {
                Text("AI Provider")
            } footer: {
                Text("Your API key is stored in macOS Keychain and used for AI actions.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

            Section {
                if let root = model.rootURL {
                    LabeledContent("Current folder") {
                        Text(root.path)
                            .lineLimit(2)
                            .truncationMode(.middle)
                            .textSelection(.enabled)
                    }
                } else {
                    LabeledContent("Current folder", value: "None selected")
                }
                Button("Choose Folder…", systemImage: "folder") { chooseSettingsFolder() }.disabled(model.isBusy || model.isSavingRules)
                DisclosureGroup("Saved folders", isExpanded: $savedFoldersExpanded) {
                    if bookmarks.folders.isEmpty {
                        Text("No saved folders")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    } else {
                        ForEach(bookmarks.folders) { folder in
                            HStack {
                                Label(folder.name, systemImage: "folder")
                                Spacer()
                                Button {
                                    folderToRemove = folder
                                } label: {
                                    Image(systemName: "minus.circle")
                                }
                                .buttonStyle(.borderless)
                                .help("Remove from saved folders")
                                .accessibilityLabel("Remove \(folder.name) from saved folders")
                            }
                        }
                    }
                }
            } header: {
                Text("Folder Access")
            } footer: {
                Text("Choose a folder again if it has moved or macOS has revoked access.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

        }
        .formStyle(.grouped)
        .padding(16)
        .onChange(of: focusedField) { _, field in model.isTextEditingFocus = field != nil }
        .onDisappear {
            model.isTextEditingFocus = false
            keyEntry = ""
        }
        .confirmationDialog("Remove the saved API key?", isPresented: $showKeyRemoval, titleVisibility: .visible) {
            Button("Remove Key", role: .destructive) { Task { await updateKey("") } }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("AI actions will need a new key before they can connect to your provider.")
        }
        .confirmationDialog("Remove saved folder?", isPresented: Binding(
            get: { folderToRemove != nil },
            set: { if !$0 { folderToRemove = nil } }
        ), titleVisibility: .visible) {
            if let folder = folderToRemove {
                Button("Remove \(folder.name)", role: .destructive) {
                    model.removeSavedFolder(folder)
                    folderToRemove = nil
                }
            }
            Button("Cancel", role: .cancel) { folderToRemove = nil }
        } message: {
            Text("This removes the folder from Sorta’s sidebar. Its files stay in place.")
        }
    }

    @MainActor
    private func updateKey(_ key: String) async {
        guard !isSavingKey else { return }
        isSavingKey = true
        keyFeedback = nil
        await model.saveAPIKey(key)
        keyFeedback = model.statusMessage
        model.dismissMessage()
        keyEntry = ""
        isSavingKey = false
    }

    @MainActor
    private func chooseSettingsFolder() {
        let panel = NSOpenPanel()
        panel.title = "Choose a folder to organize"
        panel.prompt = "Choose Folder"
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url { model.useFolder(url) }
    }
}

struct SettingsWindow: View {
    @ObservedObject var model: WorkspaceModel

    var body: some View {
        SettingsScreen(model: model)
            .navigationTitle("Sorta Settings")
    }
}
