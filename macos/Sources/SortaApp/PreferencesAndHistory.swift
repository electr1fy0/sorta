import AppKit
import SortaKit
import SwiftUI

struct HistoryScreen: View {
    @ObservedObject var model: WorkspaceModel
    @State private var isLoading = false
    @State private var loadingID = UUID()
    @State private var isRecovering = false
    @State private var showRecoveryConfirmation = false

    var body: some View {
        Group {
            if model.rootURL == nil {
                ContentUnavailableView {
                    Label("Choose a folder", systemImage: "folder")
                } description: {
                    Text("Select a folder in the workspace to see its changes.")
                } actions: {
                    Button("Organize Files") { model.page = .workspace }
                }
            } else if isLoading && model.historyRecords.isEmpty && model.recoveryRecords.isEmpty {
                ProgressView("Loading history…")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if model.historyRecords.isEmpty && model.recoveryRecords.isEmpty {
                ContentUnavailableView {
                    Label("No changes yet", systemImage: "clock.arrow.circlepath")
                } description: {
                    Text("Changes you apply to this folder will appear here.")
                } actions: {
                    Button("Organize Files") { model.page = .workspace }
                }
            } else {
                VStack(spacing: 0) {
                    if !model.recoveryRecords.isEmpty {
                        recoveryPanel
                            .padding(16)
                        Divider()
                    }
                    HSplitView {
                        historyList
                            .frame(minWidth: 180, idealWidth: 225, maxWidth: 300, maxHeight: .infinity)
                        historyDetail
                            .frame(minWidth: 260, maxWidth: .infinity, maxHeight: .infinity)
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .toolbar {
            if model.rootURL != nil {
                ToolbarItem(placement: .primaryAction) {
                    Button {
                        Task { await refresh() }
                    } label: {
                        Label("Refresh History", systemImage: "arrow.clockwise")
                            .labelStyle(.iconOnly)
                    }
                    .help("Refresh History")
                    .disabled(isLoading || isRecovering || model.isBusy)
                }
            }
        }
        .task(id: model.rootURL?.path) {
            if model.rootURL != nil { await refresh() }
        }
        .confirmationDialog("Recover interrupted changes?", isPresented: $showRecoveryConfirmation, titleVisibility: .visible) {
            Button("Recover Changes") {
                isRecovering = true
                Task {
                    defer { isRecovering = false }
                    await model.recover()
                    await refresh()
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Sorta will try to restore affected files to their original locations without overwriting other files.")
        }
    }

    private var recoveryPanel: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline) {
                Label("Interrupted changes need attention", systemImage: "exclamationmark.triangle.fill")
                    .font(.headline)
                    .foregroundStyle(.orange)
                Spacer()
                Button("Recover Changes…") { showRecoveryConfirmation = true }
                    .disabled(model.isBusy || isRecovering)
            }
            Text("Inspect the affected files before trying to restore them.")
                .font(.callout)
                .foregroundStyle(.secondary)
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(model.recoveryRecords) { record in
                        HStack {
                            Text(historyDate(record.createdAt))
                                .font(.callout)
                            Spacer()
                            Button("Inspect Files") {
                                Task { await model.selectHistoryRecord(record) }
                            }
                            .disabled(model.isBusy || isRecovering)
                        }
                    }
                }
            }
            .frame(maxHeight: 132)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.orange.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
    }

    private var historyList: some View {
        VStack(spacing: 0) {
            if model.historyRecords.isEmpty {
                Text("No saved changes")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .padding(16)
            } else {
                List(selection: Binding(
                    get: { model.selectedTransaction?.id },
                    set: { id in
                        guard let record = model.historyRecords.first(where: { $0.id == id }) else { return }
                        Task { await model.selectHistoryRecord(record) }
                    }
                )) {
                    ForEach(model.historyRecords) { record in
                        HStack(alignment: .top, spacing: 8) {
                            Image(systemName: historySymbol(record))
                                .foregroundStyle(historyTint(record))
                                .accessibilityHidden(true)
                            VStack(alignment: .leading, spacing: 3) {
                                Text(historyDate(record.createdAt))
                                    .font(.callout.weight(.medium))
                                Text("\(historyStatus(record)) · \(changeCount(record))")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .padding(.vertical, 4)
                        .tag(record.id)
                    }
                }
                .listStyle(.inset)
                .disabled(isLoading || isRecovering)
                .accessibilityLabel("Change history")
            }
            if model.historyCanGoBack || model.historyNextCursor != nil {
                Divider()
                HStack {
                    Text("\(model.historyTotal.formatted()) entries")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button {
                        Task { await moveHistoryPage(forward: false) }
                    } label: {
                        Label("Previous History Page", systemImage: "chevron.left")
                    }
                    .labelStyle(.iconOnly)
                    .help("Previous History Page")
                    .disabled(!model.historyCanGoBack || isLoading || isRecovering)
                    Button {
                        Task { await moveHistoryPage(forward: true) }
                    } label: {
                        Label("Next History Page", systemImage: "chevron.right")
                    }
                    .labelStyle(.iconOnly)
                    .help("Next History Page")
                    .disabled(model.historyNextCursor == nil || isLoading || isRecovering)
                }
                .buttonStyle(.borderless)
                .padding(12)
            }
        }
    }

    @ViewBuilder
    private var historyDetail: some View {
        if let record = model.selectedTransaction {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    VStack(alignment: .leading, spacing: 4) {
                        Label(historyStatus(record), systemImage: historySymbol(record))
                            .font(.title2.weight(.semibold))
                            .foregroundStyle(historyTint(record))
                        Text(historyDate(record.createdAt))
                            .font(.callout)
                            .foregroundStyle(.secondary)
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        LabeledContent("Folder") {
                            Text(record.root)
                                .lineLimit(2)
                                .truncationMode(.middle)
                                .textSelection(.enabled)
                        }
                        LabeledContent("Changes", value: changeCount(record))
                        HStack {
                            if record.canUndo {
                                Button("Preview Undo…") {
                                    Task { await model.previewUndo(record) }
                                }
                                .disabled(model.isBusy || isRecovering)
                            }
                            Button("Show in Finder") {
                                NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: record.root)])
                            }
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
                .padding(20)
                .frame(maxWidth: .infinity, alignment: .topLeading)
            }
        } else {
            ContentUnavailableView("Select a change", systemImage: "clock", description: Text("Choose an entry to inspect its files."))
        }
    }

    @MainActor
    private func refresh() async {
        guard let root = model.rootURL else { return }
        let id = UUID()
        loadingID = id
        isLoading = true
        defer { if loadingID == id { isLoading = false } }
        await model.loadHistory()
        guard !Task.isCancelled, model.rootURL == root else { return }
        await model.inspectRecovery()
        guard !Task.isCancelled, model.rootURL == root else { return }
        await selectVisibleHistoryIfNeeded()
    }

    @MainActor
    private func moveHistoryPage(forward: Bool) async {
        guard !isLoading, let root = model.rootURL else { return }
        let id = UUID()
        loadingID = id
        isLoading = true
        defer { if loadingID == id { isLoading = false } }
        if forward { await model.loadNextHistoryPage() }
        else { await model.loadPreviousHistoryPage() }
        guard model.rootURL == root else { return }
        await selectVisibleHistoryIfNeeded()
    }

    @MainActor
    private func selectVisibleHistoryIfNeeded() async {
        guard let first = model.historyRecords.first else { return }
        if !model.historyRecords.contains(where: { $0.id == model.selectedTransaction?.id }) {
            await model.selectHistoryRecord(first)
        }
    }

    private func changeCount(_ record: TransactionRecord) -> String {
        let count = record.operationCount ?? record.operations?.count ?? 0
        return "\(count.formatted()) \(count == 1 ? "change" : "changes")"
    }

    private func historyStatus(_ record: TransactionRecord) -> String {
        if record.isUndone == true { return "Undone" }
        switch record.status {
        case "committed":
            if record.requestKey?.hasPrefix("watch-") == true { return "Auto-Sorted" }
            return record.undoOf == nil ? "Applied" : "Undo completed"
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

    private func historyTint(_ record: TransactionRecord) -> Color {
        switch record.status {
        case "needs_attention", "prepared", "staging", "placing", "rolling_back",
             "committed_with_warning", "committed_with_cleanup_warning":
            return .orange
        default:
            return Color(nsColor: .secondaryLabelColor)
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
        VStack(alignment: .leading, spacing: 5) {
            Label(operation.displayAction, systemImage: symbol)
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

    private var symbol: String {
        switch operation.kind {
        case "move": "arrow.right"
        case "rename": "textformat"
        case "dedupe": "doc.on.doc"
        case "mkdir": "folder.badge.plus"
        case "rmdir": "folder"
        default: "doc"
        }
    }

    private func pathLine(_ title: String, path: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(title)
                .font(.caption.weight(.medium))
                .foregroundStyle(.secondary)
                .frame(width: 32, alignment: .leading)
            Text(path)
                .font(.callout)
                .textSelection(.enabled)
        }
    }
}

struct SettingsScreen: View {
    @ObservedObject var model: WorkspaceModel
    @State private var copied = false

    var body: some View {
        Form {
            Section {
                Text("Preview changes from Terminal or a coding assistant.")
                    .foregroundStyle(.secondary)
                Text(previewCommand)
                    .font(.system(.callout, design: .monospaced))
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 6))
                HStack {
                    Spacer()
                    Button {
                        NSPasteboard.general.clearContents()
                        copied = NSPasteboard.general.setString(previewCommand, forType: .string)
                    } label: {
                        Label(copied ? "Copied" : "Copy Command", systemImage: copied ? "checkmark" : "doc.on.doc")
                    }
                }
            } header: {
                Text("Command Line")
            } footer: {
                Text("The preview command leaves your files unchanged.")
            }

            Section {
                Text("Sorta accesses folders you choose. If a folder moves or access is denied, choose it again in the main window.")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            } header: {
                Text("Folder Access")
            }
        }
        .formStyle(.grouped)
        .padding(12)
        .onChange(of: previewCommand) { _, _ in copied = false }
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled { copied = false }
        }
    }

    private var previewCommand: String {
        let cli = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/sorta").path
        let folder = model.rootURL.map { shellQuote($0.path) } ?? "."
        let command = shellQuote(cli) + " machine preview " + folder
        switch model.mode {
        case .rename: return command + " --mode rename --case " + model.renameCase.rawValue
        case .duplicates: return command + " --mode duplicates"
        default: return command
        }
    }

    private func shellQuote(_ value: String) -> String {
        "'" + value.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }
}

struct SettingsWindow: View {
    @ObservedObject var model: WorkspaceModel

    var body: some View {
        SettingsScreen(model: model)
            .navigationTitle("Sorta Settings")
    }
}
