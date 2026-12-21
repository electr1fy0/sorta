import AppKit
import SortaKit
import SwiftUI
import UniformTypeIdentifiers

@main
struct SortaApp: App {
    @StateObject private var workspace = WorkspaceModel()
    @StateObject private var watcher = FolderWatcher()
    @NSApplicationDelegateAdaptor(SmokeTestDelegate.self) private var appDelegate

    var body: some Scene {
        WindowGroup {
            MainWindowView(model: workspace, watcher: watcher)
                .environmentObject(workspace)
                .frame(minWidth: 920, minHeight: 620)
                .onAppear { appDelegate.workspace = workspace; appDelegate.watcher = watcher }
                .task {
                    if !CommandLine.arguments.contains("--smoke-test") { watcher.sync(workspace.bookmarks); await workspace.connect() }
                }
        }
        .defaultSize(width: 1160, height: 780)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("Add Folder…") { chooseFolder() }
                    .disabled(workspace.isBusy || workspace.isSavingRules)
                    .keyboardShortcut("o", modifiers: .command)
            }
            CommandGroup(after: .sidebar) {
                Button("Global Rules") { Task { await workspace.openRules(.global) } }
                    .keyboardShortcut("r", modifiers: [.command, .shift])
                    .disabled(workspace.isBusy || workspace.isSavingRules)
                Group {
                    Button("Organize") { workspace.returnToFolder(.workspace) }.keyboardShortcut("1")
                    Button("Folder Rules") { Task { await workspace.openRules(.folder) } }.keyboardShortcut("2")
                    Button("Folder History") { workspace.returnToFolder(.history) }.keyboardShortcut("3")
                }.disabled(workspace.rootURL == nil || workspace.isBusy || workspace.isSavingRules)
            }
            CommandGroup(after: .undoRedo) {
                Button("Preview Undo") {
                    guard let record = workspace.historyRecords.first(where: \.canUndo) else { return }
                    Task { await workspace.previewUndo(record) }
                }
                .keyboardShortcut("z", modifiers: .command)
                .disabled(workspace.page != .workspace || workspace.isTextEditingFocus || workspace.isBusy || workspace.historyRecords.first(where: \.canUndo) == nil)
            }
        }
        Settings {
            SettingsWindow(model: workspace)
                .environmentObject(workspace)
                .frame(width: 500, height: 330)
        }
    }

    @MainActor
    private func chooseFolder() {
        let panel = NSOpenPanel()
        panel.title = "Choose a folder to organize"
        panel.prompt = "Add Folder"
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url { workspace.useFolder(url) }
    }
}

@MainActor
private final class SmokeTestDelegate: NSObject, NSApplicationDelegate {
    weak var workspace: WorkspaceModel?
    weak var watcher: FolderWatcher?
    private var smokeTestMode = false
    private var terminationPending = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        guard CommandLine.arguments.contains("--smoke-test") else { return }
        smokeTestMode = true
        NSApp.setActivationPolicy(.prohibited)
        NSApp.hide(nil)
        let client = EngineClient()
        Task { @MainActor in
            do {
                let request = try await client.request("hello", params: [:])
                var hello: EngineHello?
                for try await response in request.events {
                    guard response.requestID == request.requestID else { continue }
                    if response.event == "failed" {
                        throw EngineProtocolError.requestFailed(response.error?.code ?? "engine_error", response.error?.message ?? "Handshake failed")
                    }
                    if response.event == "completed" { hello = try response.decodeResult(EngineHello.self) }
                }
                guard let hello, hello.protocolVersion == 1 else { throw EngineProtocolError.unsupportedProtocol(hello?.protocolVersion ?? -1) }
                print("sorta-engine \(hello.engineVersion) protocol v\(hello.protocolVersion): \(hello.capabilities.joined(separator: ", "))")
                await client.shutdown()
                NSApp.terminate(nil)
            } catch {
                fputs("Sorta engine smoke test failed: \(error.localizedDescription)\n", stderr)
                await client.shutdown()
                exit(1)
            }
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if smokeTestMode || terminationPending { return .terminateNow }
        guard let workspace else { return .terminateNow }
        if workspace.hasUnsavedRules || workspace.isSavingRules {
            let alert = NSAlert()
            alert.messageText = workspace.isSavingRules ? "Saving rules…" : "Discard unsaved rules?"
            alert.addButton(withTitle: "Keep Editing")
            if !workspace.isSavingRules { alert.addButton(withTitle: "Discard and Quit") }
            guard alert.runModal() == .alertSecondButtonReturn else { return .terminateCancel }
        }
        terminationPending = true
        Task { @MainActor in
            await watcher?.shutdown()
            if workspace.isBusy || workspace.activeRequestID != nil {
                await workspace.cancelCurrentJob()
                _ = await workspace.waitForSafeStop(timeoutSeconds: 25)
            }
            await workspace.shutdownEngine(gracefulTimeout: 8)
            NSApp.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

private struct MainWindowView: View {
    @ObservedObject var model: WorkspaceModel
    @ObservedObject private var bookmarks: FolderBookmarkStore
    @State private var isDropTargeted = false

    @ObservedObject var watcher: FolderWatcher
    private enum Destination: Hashable { case global, folder(UUID) }

    init(model: WorkspaceModel, watcher: FolderWatcher) {
        self.watcher = watcher
        self.model = model
        _bookmarks = ObservedObject(wrappedValue: model.bookmarks)
    }

    var body: some View {
        NavigationSplitView {
            sidebar
                .navigationSplitViewColumnWidth(min: 185, ideal: 218, max: 290)
        } detail: {
            mainContent
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .safeAreaInset(edge: .top, spacing: 0) { notice }
                .overlay {
                    if isDropTargeted {
                        RoundedRectangle(cornerRadius: 14)
                            .stroke(.tint, style: StrokeStyle(lineWidth: 3, dash: [10]))
                            .background(.tint.opacity(0.06), in: RoundedRectangle(cornerRadius: 14))
                            .padding(12)
                            .allowsHitTesting(false)
                    }
                }
                .dropDestination(for: URL.self) { urls, _ in
                    guard !navigationLocked, urls.count == 1, let url = urls.first, url.isFileURL else { return false }
                    model.useFolder(url)
                    return true
                } isTargeted: { isDropTargeted = $0 }
        }
        .background(.background)
        .navigationTitle(global ? "Global Rules" : model.rootURL?.lastPathComponent ?? "Sorta")
        .toolbar {
            if !global, model.rootURL != nil {
                ToolbarItem(placement: .principal) {
                    Picker("Folder view", selection: Binding(get: { model.page }, set: { page in
                        if page == .rules { Task { await model.openRules(.folder) } }
                        else { model.returnToFolder(page) }
                    })) {
                        Text("Organize").tag(WorkspacePage.workspace)
                        Text(model.hasUnsavedRules ? "Rules •" : "Rules").tag(WorkspacePage.rules)
                        Text("History").tag(WorkspacePage.history)
                    }
                    .labelsHidden().pickerStyle(.segmented).fixedSize()
                    .disabled(navigationLocked)
                }
            }
        }
        .onChange(of: bookmarks.folders) { _, _ in watcher.sync(bookmarks) }
        .onChange(of: watcher.lastMove) { _, _ in
            if model.page == .history && !model.isBusy { Task { await model.loadHistory() } }
        }
    }

    private var global: Bool { model.page == .rules && model.ruleEditingScope == .global }
    private var navigationLocked: Bool { model.isBusy || model.isSavingRules || model.isLoadingRules }

    private var selection: Binding<Destination?> {
        Binding(get: {
            global ? .global : model.currentFolderID.map(Destination.folder)
        }, set: { destination in
            guard !navigationLocked else { return }
            switch destination {
            case .global: Task { await model.openRules(.global) }
            case .folder(let id):
                if let folder = bookmarks.folders.first(where: { $0.id == id }) {
                    model.openSavedFolder(folder)
                }
            case nil: break
            }
        })
    }

    private var sidebar: some View {
        List(selection: selection) {
            Label("Global Rules", systemImage: "slider.horizontal.3")
                .tag(Destination.global)
            if !bookmarks.folders.isEmpty {
                Section("Folders") {
                    ForEach(bookmarks.folders) { folder in
                        HStack {
                            Label(folder.name, systemImage: "folder").lineLimit(1).truncationMode(.middle)
                            Spacer()
                            if let error = watcher.errors[folder.id] {
                                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange).help(error)
                            } else if watcher.enabled.contains(folder.id) {
                                Image(systemName: "bolt.fill").font(.caption).help("Auto-Sort is on")
                            }
                        }
                        .tag(Destination.folder(folder.id))
                        .contextMenu {
                            Button("Show in Finder") {
                                if let url = bookmarks.resolve(folder) { NSWorkspace.shared.activateFileViewerSelecting([url]) }
                            }
                            Divider()
                            Button("Remove from Sidebar") { model.removeSavedFolder(folder) }
                        }
                    }
                }
            }
        }
        .listStyle(.sidebar)
        .disabled(navigationLocked)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            HStack {
                Button("Add Folder…", systemImage: "plus", action: chooseFolder)
                    .help("Add Folder (⌘O)").disabled(navigationLocked)
                Spacer()
                SettingsLink { Label("Settings", systemImage: "gearshape").labelStyle(.iconOnly) }
                    .help("Settings (⌘,)")
            }
            .buttonStyle(.borderless)
            .padding(.horizontal, 16).padding(.vertical, 12)
            .background(.bar).overlay(alignment: .top) { Divider() }
        }
    }

    @ViewBuilder
    private var notice: some View {
        if model.connectedEngine == nil, case .failed = model.state {
            HStack {
                Label("Sorta couldn’t start.", systemImage: "exclamationmark.triangle")
                Button("Try Again") { Task { await model.connect() } }
            }.padding()
        } else if !model.statusMessage.isEmpty && !model.isBusy {
            HStack(spacing: 12) {
                Text(model.statusMessage).textSelection(.enabled).lineLimit(4)
                Spacer()
                if case .recoveryRequired = model.state, model.page != .history {
                    Button("View History") { model.page = .history }
                }
                Button { model.dismissMessage() } label: { Image(systemName: "xmark.circle.fill") }
                    .buttonStyle(.plain).accessibilityLabel("Dismiss")
            }.padding(.horizontal, 24).padding(.vertical, 12).background(.bar)
        }
    }

    @ViewBuilder
    private var mainContent: some View {
        if model.rootURL == nil && !global && model.page != .settings {
            WelcomeScreen(chooseFolder: chooseFolder)
        } else {
            contentForPage
        }
    }

    @ViewBuilder private var contentForPage: some View {
        switch model.page {
        case .workspace: WorkspaceScreen(model: model, watcher: watcher)
        case .rules: RulesScreen(model: model).id(model.ruleEditingScope)
        case .history: HistoryScreen(model: model)
        case .settings: SettingsScreen(model: model)
        }
    }

    @MainActor
    private func chooseFolder() {
        let panel = NSOpenPanel()
        panel.title = "Choose a folder to organize"
        panel.prompt = "Add Folder"
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url { model.useFolder(url) }
    }
}

private struct WorkspaceScreen: View {
    @ObservedObject var model: WorkspaceModel
    @ObservedObject var watcher: FolderWatcher
    @State private var filterText = ""
    @FocusState private var textInputFocused: Bool

    private var visibleOperations: [SortaKit.Operation] {
        guard !filterText.isEmpty else { return model.operations }
        return model.operations.filter {
            $0.source.localizedCaseInsensitiveContains(filterText) ||
            $0.destination.localizedCaseInsensitiveContains(filterText) ||
            $0.reason.localizedCaseInsensitiveContains(filterText)
        }
    }

    var body: some View {
        Group {
            if model.state == .completed {
                VStack(spacing: 16) {
                    Image(systemName: "checkmark.circle.fill").font(.system(size: 48)).foregroundStyle(.green)
                    Text("Changes applied").font(.title.bold())
                    Text("You can review or undo these changes in History.").foregroundStyle(.secondary)
                    HStack {
                        Button("View History") { model.page = .history }
                        Button("Done") { model.closePreview() }.buttonStyle(.borderedProminent)
                    }.controlSize(.large)
                }
            } else if model.activePlan == nil {
                setupScreen
            } else {
                reviewScreen
            }
        }
        .padding(20)
        .onChange(of: textInputFocused) { _, focused in model.isTextEditingFocus = focused }
        .onDisappear { model.isTextEditingFocus = false }
    }

    private var setupScreen: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                if let url = model.rootURL {
                    HStack {
                        Label(url.path, systemImage: "folder.fill")
                            .foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                            .help(url.path).draggable(url)
                        Spacer()
                        Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([url]) }
                            .buttonStyle(.link)
                    }
                }
                Text("Organize Files").font(.title2.weight(.semibold))
                VStack(spacing: 0) {
                    action(.rules, "Sort into folders", "Move files using your rules.", .blue)
                    Divider().padding(.leading, 52)
                    action(.rename, "Rename files", "Make file names consistent.", .orange)
                    Divider().padding(.leading, 52)
                    action(.duplicates, "Find duplicates", "Keep one copy and set the others aside for undo.", .teal)
                }
                .background(.background.secondary, in: RoundedRectangle(cornerRadius: 12))
                .overlay(RoundedRectangle(cornerRadius: 12).stroke(.quaternary))
                if model.mode == .rename {
                    Picker("Name format", selection: $model.renameCase) {
                        ForEach(RenameCase.allCases) { Text($0.displayName).tag($0) }
                    }.fixedSize()
                    Text("summer trip.jpg → " + renameExample)
                        .font(.callout).foregroundStyle(.secondary)
                } else if model.mode == .duplicates {
                    Text("Extra copies stay on disk so you can restore them from History.")
                        .font(.callout).foregroundStyle(.secondary)
                }
                HStack {
                    if model.mode == .rules || model.hasUnsavedRules {
                        Button("Edit Folder Rules") { Task { await model.openRules(.folder) } }.keyboardShortcut("r", modifiers: .command)
                    }
                    Spacer()
                    Button("Preview Changes") { Task { await model.analyze() } }
                        .keyboardShortcut(.return, modifiers: .command)
                        .buttonStyle(.borderedProminent).controlSize(.large)
                        .disabled(model.connectedEngine == nil)
                }
                if let id = model.currentFolderID, let url = model.rootURL {
                    Divider()
                    VStack(alignment: .leading, spacing: 6) {
                        Toggle(isOn: Binding(get: { watcher.enabled.contains(id) },
                            set: { watcher.setEnabled($0, id: id, url: url) })) {
                            Text("Auto-Sort").font(.headline)
                        }.toggleStyle(.switch)
                        Text("While Sorta is open, move new files in this folder using saved rules. Existing files and subfolders stay untouched.")
                            .foregroundStyle(.secondary).font(.callout).fixedSize(horizontal: false, vertical: true)
                        if let error = watcher.errors[id] {
                            Label("Paused. " + error + " Turn Auto-Sort off and on to retry.", systemImage: "exclamationmark.triangle")
                                .foregroundStyle(.orange).font(.callout)
                        } else if let date = watcher.lastMove[id] {
                            Button("Sorted new files at " + date.formatted(date: .omitted, time: .shortened) + " · View History") {
                                model.returnToFolder(.history)
                            }.buttonStyle(.link)
                        }
                    }
                }
            }.frame(maxWidth: 590).padding(.vertical, 24).padding(.horizontal, 16)
                .frame(maxWidth: .infinity)
        }
        .disabled(model.isBusy)
        .overlay { if model.isBusy { ProgressPanel(model: model).frame(maxWidth: 480).background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12)) } }
    }

    private var renameExample: String {
        switch model.renameCase {
        case .lower: "summer trip.jpg"
        case .upper: "SUMMER TRIP.jpg"
        case .title: "Summer Trip.jpg"
        case .snake: "summer_trip.jpg"
        case .kebab: "summer-trip.jpg"
        case .camel: "summerTrip.jpg"
        case .pascal: "SummerTrip.jpg"
        }
    }

    private func action(_ mode: SortMode, _ title: String, _ detail: String, _ color: Color) -> some View {
        Button { model.mode = mode } label: {
            HStack(spacing: 12) {
                Image(systemName: mode.symbol).font(.title2).foregroundStyle(color).frame(width: 28)
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).font(.body.weight(.medium))
                    Text(detail).font(.callout).foregroundStyle(.secondary)
                }
                Spacer()
                Image(systemName: model.mode == mode ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(model.mode == mode ? Color.accentColor : Color.secondary.opacity(0.4)).font(.title3)
            }.padding(.horizontal, 14).padding(.vertical, 11).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityAddTraits(model.mode == mode ? .isSelected : [])
    }

    private var reviewScreen: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .firstTextBaseline) {
                Button { model.closePreview() } label: { Image(systemName: "chevron.left") }
                    .keyboardShortcut("[", modifiers: .command)
                    .disabled(model.isBusy).accessibilityLabel("Back")
                VStack(alignment: .leading, spacing: 4) {
                    Text(model.activePlan?.mode == "undo" ? "Review undo" : "Review changes")
                        .font(.title2.weight(.semibold))
                    Text("\(model.operationTotal) proposed change\(model.operationTotal == 1 ? "" : "s") in \(model.rootURL?.lastPathComponent ?? "folder")")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                if !model.operations.isEmpty { TextField("Filter this page", text: $filterText)
                    .textFieldStyle(.roundedBorder)
                    .frame(width: 230)
                    .focused($textInputFocused)
                    .onCommand(#selector(NSResponder.performTextFinderAction(_:))) { textInputFocused = true }
                    .accessibilityLabel("Filter operations by path or reason") }
            }

            if !model.activeWarnings.isEmpty {
                WarningsPanel(warnings: model.activeWarnings)
            }
            if model.mode == .duplicates, model.duplicateGroupTotal > 0 {
                DuplicateKeeperPanel(model: model, groups: model.duplicateGroups)
            }
            if model.isBusy { ProgressPanel(model: model) }
            if model.hasUnsavedRules {
                Button("Review unsaved rules before applying changes") { model.page = .rules }
            }

            if model.operations.isEmpty {
                ContentUnavailableView("No changes proposed", systemImage: "checkmark.circle", description: Text("This folder already matches the selected action."))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                reviewTable
            }
            if !model.operations.isEmpty { reviewFooter }
        }
    }

    private var reviewTable: some View {
        Table(visibleOperations) {
            TableColumn("Use") { operation in
                Toggle("Include \(operation.source)", isOn: Binding(
                    get: { model.visibleSelectedOperationIDs(for: [operation]).contains(operation.id) },
                    set: { model.setIncluded(operation, $0) }
                )).labelsHidden().toggleStyle(.checkbox).disabled(model.isBusy)
            }.width(36)
            TableColumn("Action") { operation in
                Label(operation.displayAction, systemImage: symbol(for: operation.kind))
                    .lineLimit(1)
                    .accessibilityLabel(operation.displayAction)
            }
            .width(min: 100, ideal: 125)
            TableColumn("Current path") { operation in
                Text(operation.source.isEmpty ? "—" : operation.source).lineLimit(1).truncationMode(.middle).help(operation.source)
            }
            .width(min: 190, ideal: 300)
            TableColumn("Proposed path") { operation in
                Text(operation.kind == "dedupe" ? "Set aside for undo" : operation.destination).lineLimit(1).truncationMode(.middle).help(operation.destination + " • " + operation.reason + " • " + operation.displaySize)
            }
            .width(min: 190, ideal: 300)
        }
        .accessibilityLabel("Proposed file changes")
        .overlay {
            if model.isBusy { Rectangle().fill(.background.opacity(0.35)) }
            else if visibleOperations.isEmpty && !filterText.isEmpty { ContentUnavailableView.search(text: filterText) }
        }
    }

    private var reviewFooter: some View {
        VStack(spacing: 10) {
            HStack {
                if model.operationTotal > model.operations.count { Button("Select Page") { model.selectCurrentPage() }
                    .disabled(model.operations.isEmpty || model.isBusy) }
                Button("Select All Changes") { model.selectAllChanges() }
                    .keyboardShortcut("a", modifiers: [.command, .shift])
                    .disabled(model.operationTotal == 0 || model.isBusy || (model.allChangesSelected && model.excludedOperationIDs.isEmpty))
                Button("Clear Selection") { model.clearSelection() }
                    .disabled((model.selectedCount == 0 && !model.allChangesSelected) || model.isBusy)
                Spacer()
                if model.operationTotal > model.operations.count {
                Button("Previous") { Task { await model.loadPreviousPage() } }
                    .disabled(!model.canGoBack || model.isBusy)
                Text("\(model.currentCursor + 1)–\(min(model.currentCursor + model.operations.count, model.operationTotal)) of \(model.operationTotal)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .frame(minWidth: 125)
                Button("Next") { Task { await model.loadNextPage() } }
                    .disabled(model.nextCursor == nil || model.isBusy)
                }
            }
            HStack(spacing: 10) {
                Label("\(model.selectedCount) selected", systemImage: "checkmark.circle")
                Text("•").foregroundStyle(.secondary)
                Text(ByteCountFormatter.string(fromByteCount: model.selectedBytes, countStyle: .file))
                    .foregroundStyle(.secondary)
                if model.duplicatePlanNeedsRebuild {
                    Button("Update Preview") { Task { await model.rebuildDuplicatePlan() } }
                        .buttonStyle(.link)
                }
                Spacer()
                Button("Apply Selected", systemImage: "checkmark") {
                    Task { await model.applySelected() }
                }
                .buttonStyle(.borderedProminent)
                .disabled(!model.canApply)
                .help("Validate and apply only the selected operations")
            }
            .font(.callout)
        }
        .padding(.top, 8)
    }

    private func symbol(for kind: String) -> String {
        switch kind {
        case "move": "arrow.right"
        case "rename": "textformat"
        case "dedupe": "doc.on.doc"
        case "mkdir": "folder.badge.plus"
        default: "doc"
        }
    }
}

private struct WelcomeScreen: View {
    let chooseFolder: () -> Void
    var body: some View {
        VStack(spacing: 18) {
            Image(systemName: "folder.fill")
                .font(.system(size: 58, weight: .light))
                .foregroundStyle(.tint)
                .accessibilityHidden(true)
            Text("Add a folder")
                .font(.largeTitle.weight(.semibold))
            Text("Drop a folder here or choose one to preview changes.")
                .font(.title3)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 510)
            Button("Add Folder…", systemImage: "folder.badge.plus", action: chooseFolder)
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .keyboardShortcut("o", modifiers: .command)

        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

private struct ProgressPanel: View {
    @ObservedObject var model: WorkspaceModel
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                if let fraction = model.progress?.fraction { ProgressView(value: fraction).frame(maxWidth: 300) }
                else { ProgressView().controlSize(.small) }
                Text(model.progress?.stage ?? "Working")
                    .font(.callout.weight(.medium))
                if let count = model.progress?.filesSeen {
                    Text("\(count.formatted()) files seen")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                if let message = model.progress?.message {
                    Text(message).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer()
            }
            Button("Cancel") { Task { await model.cancelCurrentJob() } }
                .disabled(model.state == .rollingBack)
            if model.state == .rollingBack {
                Label("Rolling back safely before stopping", systemImage: "arrow.uturn.backward.circle")
                    .font(.caption)
                    .foregroundStyle(.orange)
            }
        }
        .padding(12)
        .background(.quaternary.opacity(0.45), in: RoundedRectangle(cornerRadius: 10))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(model.progress?.stage ?? "Working"). \(model.progress?.message ?? "")")
    }
}

private struct WarningsPanel: View {
    let warnings: [String]
    var body: some View {
        DisclosureGroup {
            VStack(alignment: .leading, spacing: 6) {
                ForEach(Array(warnings.enumerated()), id: \.offset) { _, warning in
                    Label(warning, systemImage: "exclamationmark.triangle")
                        .font(.callout)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.top, 6)
        } label: {
            Label("\(warnings.count) warning\(warnings.count == 1 ? "" : "s")", systemImage: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
        }
    }
}

private struct DuplicateKeeperPanel: View {
    @ObservedObject var model: WorkspaceModel
    let groups: [DuplicateGroup]
    var body: some View {
        DisclosureGroup("\(model.duplicateGroupTotal) duplicate group\(model.duplicateGroupTotal == 1 ? "" : "s") · choose a copy to keep") {
            VStack(spacing: 8) {
                ScrollView(.horizontal) {
                    HStack(alignment: .top, spacing: 12) {
                        ForEach(groups) { group in
                            let page = model.duplicateMemberPage(for: group)
                            VStack(alignment: .leading, spacing: 8) {
                                Text("\(page.total) copies · \(ByteCountFormatter.string(fromByteCount: group.size, countStyle: .file))")
                                    .font(.caption.weight(.medium))
                                Picker("Keep copy", selection: Binding(
                                    get: { model.duplicateKeepers[group.id] ?? group.keeper },
                                    set: { model.chooseKeeper(groupID: group.id, path: $0) }
                                )) {
                                    ForEach(page.members, id: \.self) { member in
                                        Text(member).tag(member)
                                    }
                                }
                                .labelsHidden()
                                .frame(width: 300)
                                .accessibilityLabel("Keeper for duplicate group \(group.id)")
                                Text("Keeping: \(model.duplicateKeepers[group.id] ?? group.keeper)")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                                    .help(model.duplicateKeepers[group.id] ?? group.keeper)
                                HStack {
                                    Button("Previous copies") { Task { await model.loadPreviousDuplicateMembers(groupID: group.id) } }
                                        .disabled(!page.canGoBack || model.isBusy)
                                    Text("\(page.cursor + 1)–\(min(page.cursor + page.members.count, page.total)) of \(page.total)")
                                        .font(.caption.monospacedDigit())
                                        .foregroundStyle(.secondary)
                                    Button("Next copies") { Task { await model.loadNextDuplicateMembers(groupID: group.id) } }
                                        .disabled(page.nextCursor == nil || model.isBusy)
                                }
                            }
                            .padding(10)
                            .background(.quaternary.opacity(0.35), in: RoundedRectangle(cornerRadius: 8))
                        }
                    }
                    .padding(.vertical, 4)
                }
                if model.duplicateGroupTotal > groups.count || model.duplicateGroupCanGoBack {
                    HStack {
                        Button("Previous groups") { Task { await model.loadPreviousDuplicateGroups() } }
                            .disabled(!model.duplicateGroupCanGoBack || model.isBusy)
                        Text("\(model.duplicateGroupCursor + 1)–\(min(model.duplicateGroupCursor + groups.count, model.duplicateGroupTotal)) of \(model.duplicateGroupTotal)")
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(.secondary)
                        Button("Next groups") { Task { await model.loadNextDuplicateGroups() } }
                            .disabled(model.duplicateGroupNextCursor == nil || model.isBusy)
                    }
                }
            }
        }
        .font(.callout.weight(.medium))
    }
}
