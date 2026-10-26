import AppKit
import SortaKit
import SwiftUI
import UniformTypeIdentifiers

@main
struct SortaApp: App {
    @StateObject private var workspace = WorkspaceModel()
    @NSApplicationDelegateAdaptor(SmokeTestDelegate.self) private var appDelegate

    var body: some Scene {
        WindowGroup {
            MainWindowView(model: workspace)
                .environmentObject(workspace)
                .frame(minWidth: 920, minHeight: 620)
                .onAppear { appDelegate.workspace = workspace }
                .task {
                    if !CommandLine.arguments.contains("--smoke-test") { await workspace.connect() }
                }
        }
        .defaultSize(width: 1160, height: 780)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("Open Folder…") { chooseFolder() }
                    .keyboardShortcut("o", modifiers: .command)
            }
            CommandGroup(after: .undoRedo) {
                Button("Undo Latest Sorta Transaction") {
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
                .frame(width: 520, height: 560)
        }
    }

    @MainActor
    private func chooseFolder() {
        let panel = NSOpenPanel()
        panel.title = "Choose a folder to organize"
        panel.prompt = "Choose Folder"
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url { workspace.useFolder(url) }
    }
}

@MainActor
private final class SmokeTestDelegate: NSObject, NSApplicationDelegate {
    weak var workspace: WorkspaceModel?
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
        terminationPending = true
        Task { @MainActor in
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

    init(model: WorkspaceModel) {
        self.model = model
        _bookmarks = ObservedObject(wrappedValue: model.bookmarks)
    }

    var body: some View {
        NavigationSplitView {
            sidebar
                .navigationSplitViewColumnWidth(min: 210, ideal: 245, max: 300)
        } detail: {
            mainContent
                .padding(.bottom, 24)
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
                    guard let url = urls.first, url.isFileURL else { return false }
                    model.useFolder(url)
                    return true
                } isTargeted: { isDropTargeted = $0 }
        }
        .toolbar { workspaceToolbar }
        .safeAreaInset(edge: .bottom, spacing: 0) { statusBar }
        .background(.background)
        .navigationTitle(model.rootURL?.lastPathComponent ?? "Sorta")
    }

    private var sidebar: some View {
        List(selection: Binding(get: { model.page }, set: { if let page = $0 { model.page = page } })) {
            Section("Folders") {
                if bookmarks.folders.isEmpty {
                    Text("No saved folders")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                ForEach(bookmarks.folders) { folder in
                    Button {
                        model.openSavedFolder(folder)
                    } label: {
                        Label(folder.name, systemImage: "folder")
                            .lineLimit(1)
                            .help(folder.name)
                    }
                    .buttonStyle(.plain)
                    .contextMenu {
                        Button("Remove from Sidebar", role: .destructive) { model.removeSavedFolder(folder) }
                    }
                }
                Button(action: chooseFolder) {
                    Label("Choose Folder…", systemImage: "plus")
                }
                .buttonStyle(.plain)
            }
            Section("Sorta") {
                Label("Workspace", systemImage: "rectangle.3.group")
                    .tag(WorkspacePage.workspace)
                Label("Rules", systemImage: "slider.horizontal.3")
                    .tag(WorkspacePage.rules)
                Label("History", systemImage: "clock.arrow.circlepath")
                    .tag(WorkspacePage.history)
                Label("Settings", systemImage: "gearshape")
                    .tag(WorkspacePage.settings)
            }
        }
        .listStyle(.sidebar)
        .accessibilityLabel("Sorta navigation")
    }

    @ToolbarContentBuilder
    private var workspaceToolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            Picker("Action", selection: $model.mode) {
                ForEach(SortMode.allCases) { mode in
                    Label(mode.title, systemImage: mode.symbol).tag(mode)
                }
            }
            .pickerStyle(.menu)
            .labelsHidden()
            .disabled(model.isBusy)
            .accessibilityLabel("Analysis action")

            if model.isBusy {
                Button("Cancel", systemImage: "stop.circle") {
                    Task { await model.cancelCurrentJob() }
                }
                .help("Ask the engine to stop at a safe point")
            } else {
                Button("Analyze", systemImage: "sparkle.magnifyingglass") {
                    Task { await model.analyze() }
                }
                .buttonStyle(.borderedProminent)
                .disabled(model.rootURL == nil || model.connectedEngine == nil || (model.mode.usesAI && model.instruction.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty))
                .help("Create a reviewable plan")
            }
        }
    }

    @ViewBuilder
    private var mainContent: some View {
        switch model.page {
        case .workspace: WorkspaceScreen(model: model, chooseFolder: chooseFolder)
        case .rules: RulesScreen(model: model)
        case .history: HistoryScreen(model: model)
        case .settings: SettingsScreen(model: model)
        }
    }

    private var statusBar: some View {
        HStack(spacing: 8) {
            Circle()
                .fill(model.connectedEngine == nil ? Color.orange : Color.green)
                .frame(width: 7, height: 7)
                .accessibilityHidden(true)
            Text(model.connectedEngine.map { "Engine \($0.engineVersion)" } ?? "Engine unavailable")
                .font(.caption)
                .foregroundStyle(.secondary)
            if let root = model.rootURL {
                Divider().frame(height: 14)
                Text(root.path)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .help(root.path)
            }
            Spacer()
            Text(model.statusMessage)
                .font(.caption)
                .foregroundStyle(statusColor)
                .lineLimit(1)
                .accessibilityLabel("Status: \(model.statusMessage)")
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(.bar)
    }

    private var statusColor: Color {
        switch model.state {
        case .failed, .recoveryRequired: .orange
        default: .secondary
        }
    }

    @MainActor
    private func chooseFolder() {
        let panel = NSOpenPanel()
        panel.title = "Choose a folder to organize"
        panel.prompt = "Choose Folder"
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url { model.useFolder(url) }
    }
}

private struct WorkspaceScreen: View {
    @ObservedObject var model: WorkspaceModel
    let chooseFolder: () -> Void
    @State private var filterText = ""
    @State private var clarificationAnswers: [String] = []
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
            if model.rootURL == nil {
                WelcomeScreen(chooseFolder: chooseFolder)
            } else if model.activePlan == nil {
                setupScreen
            } else if model.state == .needsClarification {
                clarificationScreen
            } else {
                reviewScreen
            }
        }
        .padding(20)
        .onChange(of: textInputFocused) { _, focused in model.isTextEditingFocus = focused }
        .onDisappear { model.isTextEditingFocus = false }
    }

    private var setupScreen: some View {
        VStack(spacing: 20) {
            Image(systemName: model.mode.symbol)
                .font(.system(size: 42, weight: .regular))
                .foregroundStyle(.tint)
            Text(model.mode == .rules ? "Ready to organize" : "Ready for \(model.mode.title.lowercased())")
                .font(.title2.weight(.semibold))
            Text("Sorta will analyze this folder and show every proposed change for review before anything is applied.")
                .multilineTextAlignment(.center)
                .foregroundStyle(.secondary)
                .frame(maxWidth: 480)
            if model.mode == .rename {
                Picker("Case style", selection: $model.renameCase) {
                    ForEach(RenameCase.allCases) { Text($0.displayName).tag($0) }
                }
                .frame(width: 220)
            }
            if model.mode.usesAI { AIInstructionFields(model: model, textInputFocused: $textInputFocused) }
            if model.isBusy { ProgressPanel(model: model) }
            else {
                Button("Analyze Folder", systemImage: "sparkle.magnifyingglass") {
                    Task { await model.analyze() }
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .disabled(model.connectedEngine == nil || (model.mode.usesAI && model.instruction.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty))
            }
            Button("Choose a different folder…", action: chooseFolder)
                .buttonStyle(.link)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var clarificationScreen: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("A little more detail is needed", systemImage: "bubble.left.and.bubble.right")
                .font(.title2.weight(.semibold))
            if let plan = model.activePlan {
                ForEach(Array((plan.questions ?? []).enumerated()), id: \.offset) { _, question in
                    Text(question).font(.body)
                }
                ForEach(Array((plan.questions ?? []).enumerated()), id: \.offset) { index, _ in
                    TextField("Answer to question \(index + 1)", text: clarificationBinding(at: index), axis: .vertical)
                        .textFieldStyle(.roundedBorder)
                        .lineLimit(2...4)
                        .focused($textInputFocused)
                        .accessibilityLabel("Answer to question \(index + 1)")
                }
            }
            HStack {
                Button("Continue") {
                    let answers = clarificationAnswers
                    Task { await model.submitClarification(answers) }
                }
                .buttonStyle(.borderedProminent)
                .disabled(clarificationAnswers.count != model.clarificationQuestions.count || clarificationAnswers.contains { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty } || model.isBusy)
                Button("Start over") { Task { await model.analyze() } }
            }
            if model.isBusy { ProgressPanel(model: model) }
        }
        .frame(maxWidth: 620, alignment: .leading)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onAppear { clarificationAnswers = Array(repeating: "", count: model.clarificationQuestions.count) }
        .onChange(of: model.clarificationQuestions) { _, questions in clarificationAnswers = Array(repeating: "", count: questions.count) }
    }

    private func clarificationBinding(at index: Int) -> Binding<String> {
        Binding(
            get: { clarificationAnswers.indices.contains(index) ? clarificationAnswers[index] : "" },
            set: { value in
                if clarificationAnswers.indices.contains(index) { clarificationAnswers[index] = value }
                else if index == clarificationAnswers.count { clarificationAnswers.append(value) }
            }
        )
    }

    private var reviewScreen: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .firstTextBaseline) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(model.activePlan?.mode.capitalized ?? "Review")
                        .font(.title2.weight(.semibold))
                    Text("\(model.operationTotal) proposed change\(model.operationTotal == 1 ? "" : "s") in \(model.rootURL?.lastPathComponent ?? "folder")")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                TextField("Filter this page", text: $filterText)
                    .textFieldStyle(.roundedBorder)
                    .frame(width: 230)
                    .focused($textInputFocused)
                    .accessibilityLabel("Filter operations by path or reason")
            }

            if !model.activeWarnings.isEmpty {
                WarningsPanel(warnings: model.activeWarnings)
            }
            if model.mode == .duplicates, model.duplicateGroupTotal > 0 {
                DuplicateKeeperPanel(model: model, groups: model.duplicateGroups)
            }
            if model.isBusy { ProgressPanel(model: model) }

            if model.operations.isEmpty {
                ContentUnavailableView("No changes proposed", systemImage: "checkmark.circle", description: Text("This folder already matches the selected action."))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                reviewTable
            }
            reviewFooter
        }
    }

    private var reviewTable: some View {
        Table(visibleOperations, selection: Binding(
            get: { model.visibleSelectedOperationIDs(for: visibleOperations) },
            set: { model.updateVisibleSelection($0, visible: visibleOperations) }
        )) {
            TableColumn("Action") { operation in
                Label(operation.displayAction, systemImage: symbol(for: operation.kind))
                    .lineLimit(1)
                    .accessibilityLabel(operation.displayAction)
            }
            .width(min: 100, ideal: 125)
            TableColumn("Current path") { operation in
                Text(operation.source).lineLimit(1).truncationMode(.middle).help(operation.source)
            }
            .width(min: 190, ideal: 300)
            TableColumn("Proposed path") { operation in
                Text(operation.destination).lineLimit(1).truncationMode(.middle).help(operation.destination)
            }
            .width(min: 190, ideal: 300)
            TableColumn("Size") { operation in
                Text(operation.displaySize).monospacedDigit().foregroundStyle(.secondary)
            }
            .width(min: 72, ideal: 90)
            TableColumn("Why") { operation in
                Text(operation.reason).lineLimit(1).foregroundStyle(.secondary).help(operation.reason)
            }
            .width(min: 150, ideal: 210)
        }
        .accessibilityLabel("Proposed file changes")
        .overlay {
            if model.isBusy { Rectangle().fill(.background.opacity(0.35)) }
        }
    }

    private var reviewFooter: some View {
        VStack(spacing: 10) {
            HStack {
                Button("Select Page") { model.selectCurrentPage() }
                    .disabled(model.operations.isEmpty || model.isBusy)
                Button("Select All Changes") { model.selectAllChanges() }
                    .disabled(model.operationTotal == 0 || model.isBusy || (model.allChangesSelected && model.excludedOperationIDs.isEmpty))
                Button("Clear Selection") { model.clearSelection() }
                    .disabled((model.selectedCount == 0 && !model.allChangesSelected) || model.isBusy)
                Spacer()
                Button("Previous") { Task { await model.loadPreviousPage() } }
                    .disabled(!model.canGoBack || model.isBusy)
                Text("\(model.currentCursor + 1)–\(min(model.currentCursor + model.operations.count, model.operationTotal)) of \(model.operationTotal)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .frame(minWidth: 125)
                Button("Next") { Task { await model.loadNextPage() } }
                    .disabled(model.nextCursor == nil || model.isBusy)
            }
            HStack(spacing: 10) {
                Label("\(model.selectedCount) selected", systemImage: "checkmark.circle")
                Text("•").foregroundStyle(.tertiary)
                Text(ByteCountFormatter.string(fromByteCount: model.selectedBytes, countStyle: .file))
                    .foregroundStyle(.secondary)
                if model.mode == .duplicates && !model.duplicateKeepers.isEmpty {
                    Button("Rebuild duplicate plan") { Task { await model.rebuildDuplicatePlan() } }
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
            Image(systemName: "folder.badge.gearshape")
                .font(.system(size: 58, weight: .light))
                .foregroundStyle(.tint)
                .accessibilityHidden(true)
            Text("Make room for what matters")
                .font(.largeTitle.weight(.semibold))
            Text("Choose a folder. Sorta will prepare a reviewable plan, then apply only the changes you select.")
                .font(.title3)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 510)
            Button("Choose Folder…", systemImage: "folder.badge.plus", action: chooseFolder)
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .keyboardShortcut("o", modifiers: .command)
            Text("You can also drop a folder into this window.")
                .font(.caption)
                .foregroundStyle(.tertiary)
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
            if model.state == .rollingBack {
                Label("Rolling back safely before stopping", systemImage: "arrow.uturn.backward.circle")
                    .font(.caption)
                    .foregroundStyle(.orange)
            }
        }
        .padding(12)
        .background(.quaternary.opacity(0.45), in: RoundedRectangle(cornerRadius: 10))
        .accessibilityElement(children: .combine)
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

private struct AIInstructionFields: View {
    @ObservedObject var model: WorkspaceModel
    @FocusState.Binding var textInputFocused: Bool
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Describe the goal")
                .font(.callout.weight(.medium))
            TextEditor(text: $model.instruction)
                .font(.body)
                .frame(minHeight: 74, maxHeight: 110)
                .padding(4)
                .background(.background, in: RoundedRectangle(cornerRadius: 7))
                .overlay(RoundedRectangle(cornerRadius: 7).stroke(.quaternary))
                .focused($textInputFocused)
                .accessibilityLabel("Natural language file organization instruction")
            Text("AI planning sends folder names, sampled relative file names, counts, and your instruction to the configured provider. It does not upload file contents.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: 520)
    }
}

private struct RulesScreen: View {
    @ObservedObject var model: WorkspaceModel
    @State private var loadedForRoot: String?
    @FocusState private var textInputFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Rules").font(.title2.weight(.semibold))
                    Text(model.configDocument?.source ?? model.configDocument?.path ?? "Effective configuration")
                        .font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                Button("Reload") { Task { await model.loadRules() } }
                    .disabled(model.rootURL == nil)
                Button("Validate") { Task { await model.validateRules() } }
                Button("Save Rules") { Task { await model.saveRules() } }
                    .buttonStyle(.borderedProminent)
                    .disabled(model.configDocument == nil || model.configValidation?.valid == false)
            }
            if model.rootURL == nil {
                ContentUnavailableView("Choose a folder first", systemImage: "folder", description: Text("Sorta loads the effective rules for the selected folder."))
            } else {
                TextEditor(text: $model.configText)
                    .font(.system(.body, design: .monospaced))
                    .scrollContentBackground(.hidden)
                    .padding(8)
                    .background(.background, in: RoundedRectangle(cornerRadius: 8))
                    .overlay(RoundedRectangle(cornerRadius: 8).stroke(.quaternary))
                    .focused($textInputFocused)
                    .accessibilityLabel("Raw YAML rules editor")
                HStack(spacing: 8) {
                    if let validation = model.configValidation {
                        Image(systemName: validation.valid == false ? "xmark.circle.fill" : "checkmark.circle.fill")
                            .foregroundStyle(validation.valid == false ? .orange : .green)
                            .accessibilityHidden(true)
                        Text(validation.valid == false ? (validation.errors?.joined(separator: "\n") ?? "Rules are invalid.") : "Configuration validated")
                            .font(.callout)
                            .foregroundStyle(.secondary)
                    } else {
                        Text("The raw editor preserves comments and formatting. Save uses the loaded revision to detect external edits.")
                            .font(.callout).foregroundStyle(.secondary)
                    }
                    Spacer()
                    if let revision = model.configDocument?.revision {
                        Text("Revision \(revision.prefix(12))")
                            .font(.caption.monospaced()).foregroundStyle(.tertiary)
                    }
                }
            }
        }
        .task(id: model.rootURL?.path) {
            guard let root = model.rootURL?.path, loadedForRoot != root else { return }
            loadedForRoot = root
            await model.loadRules()
        }
        .onChange(of: textInputFocused) { _, focused in model.isTextEditingFocus = focused }
        .onDisappear { model.isTextEditingFocus = false }
    }
}

private struct HistoryScreen: View {
    @ObservedObject var model: WorkspaceModel
    @State private var loadedForRoot: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                VStack(alignment: .leading, spacing: 4) {
                    Text("History").font(.title2.weight(.semibold))
                    Text(model.rootURL?.path ?? "Select a folder to inspect its transactions")
                        .font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                }
                Spacer()
                Button("Refresh") { Task { await model.loadHistory(); await model.inspectRecovery() } }
                    .disabled(model.rootURL == nil)
                if !model.recoveryRecords.isEmpty {
                    Button("Recover…", systemImage: "arrow.clockwise.circle") { Task { await model.recover() } }
                        .buttonStyle(.borderedProminent)
                }
                Button("Previous") { Task { await model.loadPreviousHistoryPage() } }
                    .disabled(!model.historyCanGoBack)
                Button("More History") { Task { await model.loadNextHistoryPage() } }
                    .disabled(model.historyNextCursor == nil)
            }
            if model.rootURL == nil {
                ContentUnavailableView("No folder selected", systemImage: "clock.arrow.circlepath", description: Text("Choose a folder to see its transaction history."))
            } else {
                if !model.recoveryRecords.isEmpty {
                    recoveryPanel
                }
                HStack(spacing: 12) {
                    transactionList
                    transactionDetail
                }
            }
        }
        .task(id: model.rootURL?.path) {
            guard let root = model.rootURL?.path, loadedForRoot != root else { return }
            loadedForRoot = root
            await model.loadHistory()
            await model.inspectRecovery()
        }
    }

    private var transactionList: some View {
        List(selection: Binding(
            get: { model.selectedTransaction?.id },
            set: { id in
                if let record = model.historyRecords.first(where: { $0.id == id }) {
                    Task { await model.selectHistoryRecord(record) }
                }
            }
        )) {
            ForEach(model.historyRecords) { record in
                VStack(alignment: .leading, spacing: 5) {
                    HStack {
                        Text(record.displayStatus)
                            .font(.callout.weight(.medium))
                        Spacer()
                        Text(record.createdAt ?? "")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    Text("\(record.operationCount ?? record.operations?.count ?? 0) operation(s) · \(record.id.prefix(10))")
                        .font(.caption).foregroundStyle(.secondary)
                }
                .tag(record.id)
                .padding(.vertical, 3)
            }
        }
        .listStyle(.inset)
        .frame(minWidth: 320, idealWidth: 410)
        .accessibilityLabel("Transaction history")
    }

    private var recoveryPanel: some View {
        VStack(alignment: .leading, spacing: 8) {
            Label("Interrupted transactions", systemImage: "exclamationmark.triangle.fill")
                .font(.callout.weight(.semibold))
                .foregroundStyle(.orange)
            ForEach(model.recoveryRecords) { record in
                HStack {
                    Text("\(record.displayStatus) · \(record.id)")
                        .font(.caption.monospaced())
                        .lineLimit(1)
                    Spacer()
                    Button("Inspect files") { Task { await model.selectHistoryRecord(record) } }
                        .buttonStyle(.link)
                }
            }
            Text("Review the affected paths before recovery. Sorta will not overwrite a file that has appeared in a restore location.")
                .font(.caption).foregroundStyle(.secondary)
        }
        .padding(12)
        .background(.orange.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
    }

    @ViewBuilder
    private var transactionDetail: some View {
        if let record = model.selectedTransaction {
            VStack(alignment: .leading, spacing: 14) {
                Label(record.displayStatus, systemImage: statusSymbol(record.status))
                    .font(.title3.weight(.semibold))
                LabeledContent("Transaction", value: record.id)
                LabeledContent("Folder", value: record.root)
                LabeledContent("Created", value: record.createdAt ?? "Unknown")
                LabeledContent("Changes", value: "\(record.operationCount ?? record.operations?.count ?? 0)")
                if let warnings = record.warnings, !warnings.isEmpty {
                    WarningsPanel(warnings: warnings)
                }
                if !model.selectedTransactionOperations.isEmpty {
                    List(model.selectedTransactionOperations.prefix(40)) { operation in
                        VStack(alignment: .leading, spacing: 3) {
                            Text(operation.displayAction).font(.caption.weight(.medium))
                            Text("\(operation.source) → \(operation.destination)")
                                .font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                        }
                    }
                    .listStyle(.plain)
                    .frame(minHeight: 120)
                }
                if model.selectedTransactionOperationCanGoBack || model.selectedTransactionOperationNextCursor != nil {
                    HStack {
                        Button("Previous Changes") { Task { await model.loadPreviousTransactionOperations() } }
                            .disabled(!model.selectedTransactionOperationCanGoBack)
                        Spacer()
                        Text("\(model.selectedTransactionOperations.count) loaded · \(model.selectedTransactionOperationTotal) total")
                            .font(.caption).foregroundStyle(.secondary)
                        Spacer()
                        Button("More Changes") { Task { await model.loadMoreTransactionOperations() } }
                            .disabled(model.selectedTransactionOperationNextCursor == nil)
                    }
                }
                Spacer()
                if record.canUndo {
                    Button("Preview Undo…", systemImage: "arrow.uturn.backward") {
                        Task { await model.previewUndo(record) }
                    }
                    .buttonStyle(.borderedProminent)
                }
            }
            .padding(16)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(.quaternary.opacity(0.25), in: RoundedRectangle(cornerRadius: 10))
        } else {
            ContentUnavailableView("No transaction selected", systemImage: "clock", description: Text("Completed and interrupted transactions appear here."))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func statusSymbol(_ status: String) -> String {
        if status.contains("attention") || status.contains("failed") { return "exclamationmark.triangle" }
        if status == "committed" { return "checkmark.circle" }
        return "clock"
    }
}

private struct SettingsScreen: View {
    @ObservedObject var model: WorkspaceModel
    @State private var keyEntry = ""
    @State private var savedFoldersExpanded = true
    @FocusState private var textInputFocused: Bool

    var body: some View {
        Form {
            Section("AI provider") {
                TextField("API base URL", text: $model.baseURL)
                    .textContentType(.URL)
                    .focused($textInputFocused)
                    .accessibilityLabel("AI provider base URL")
                TextField("Model", text: $model.modelName)
                    .focused($textInputFocused)
                    .accessibilityLabel("AI model name")
                SecureField("API key", text: $keyEntry)
                    .textContentType(.password)
                    .focused($textInputFocused)
                    .accessibilityLabel("AI provider API key")
                HStack {
                    Label(model.apiKeyConfigured ? "Key stored in Keychain" : "No API key stored", systemImage: model.apiKeyConfigured ? "key.fill" : "key")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    Button("Save Key") {
                        let key = keyEntry
                        keyEntry = ""
                        Task { await model.saveAPIKey(key) }
                    }
                    .disabled(keyEntry.isEmpty)
                    Button("Remove") { Task { await model.saveAPIKey("") } }
                        .disabled(!model.apiKeyConfigured)
                }
                Text("The key is stored in macOS Keychain and sent only to the bundled helper for AI requests. It is not stored in preferences or history.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            Section("Folder access") {
                LabeledContent("Current folder", value: model.rootURL?.path ?? "None selected")
                    .lineLimit(1)
                Text("Folder bookmarks are stored in Sorta’s application preferences. Select a folder again if macOS revokes access or it has moved.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            Section("Engine") {
                LabeledContent("Status", value: model.connectedEngine?.engineVersion ?? "Unavailable")
                LabeledContent("Protocol", value: model.connectedEngine.map { "v\($0.protocolVersion)" } ?? "—")
                Button("Reconnect") { Task { await model.connect() } }
            }
        }
        .formStyle(.grouped)
        .padding(12)
        .onChange(of: textInputFocused) { _, focused in model.isTextEditingFocus = focused }
        .onDisappear { model.isTextEditingFocus = false }
    }
}

private struct SettingsWindow: View {
    @ObservedObject var model: WorkspaceModel
    var body: some View {
        SettingsScreen(model: model)
            .navigationTitle("Sorta Settings")
    }
}
