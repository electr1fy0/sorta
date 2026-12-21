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
                    .disabled(workspace.isBusy || workspace.isSavingRules)
                    .keyboardShortcut("o", modifiers: .command)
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
                    guard !model.isBusy, let url = urls.first, url.isFileURL else { return false }
                    model.useFolder(url)
                    return true
                } isTargeted: { isDropTargeted = $0 }
        }
        .background(.background)
        .navigationTitle(model.page == .workspace && model.activePlan == nil ? "Sorta" : model.rootURL?.lastPathComponent ?? "Sorta")
        .onChange(of: model.page) { _, _ in
            if model.state == .ready && !model.hasUnsavedRules { model.dismissMessage() }
        }
    }

    private var sidebar: some View {
        List(selection: Binding(get: { model.page }, set: { if let page = $0 { model.page = page } })) {
            Section {
                Label("Organize", systemImage: "folder").tag(WorkspacePage.workspace)
                if model.rootURL != nil {
                    Label(model.hasUnsavedRules ? "Rules •" : "Rules", systemImage: "slider.horizontal.3").tag(WorkspacePage.rules)
                    Label("History", systemImage: "clock.arrow.circlepath").tag(WorkspacePage.history)
                }
            }
            Section("Folders") {
                ForEach(bookmarks.folders) { folder in
                    Button {
                        model.openSavedFolder(folder)
                    } label: {
                        Label(folder.name, systemImage: "folder")
                            .lineLimit(1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .contentShape(Rectangle())
                            .help(folder.name)
                    }
                    .buttonStyle(.plain)
                    .contextMenu {
                        Button("Remove from Sidebar", role: .destructive) { model.removeSavedFolder(folder) }
                    }
                }
                Button(action: chooseFolder) {
                    Label("Choose Folder…", systemImage: "plus")
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
        .disabled(model.isBusy || model.isSavingRules)
        .safeAreaInset(edge: .bottom) {
            SettingsLink { Label("Settings", systemImage: "gearshape") }
                .buttonStyle(.plain).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading).padding(18)
        }
        .listStyle(.sidebar)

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
        if model.rootURL == nil && model.page != .settings {
            WelcomeScreen(chooseFolder: chooseFolder)
        } else {
            contentForPage
        }
    }

    @ViewBuilder private var contentForPage: some View {
        switch model.page {
        case .workspace: WorkspaceScreen(model: model, chooseFolder: chooseFolder)
        case .rules: RulesScreen(model: model)
        case .history: HistoryScreen(model: model)
        case .settings: SettingsScreen(model: model)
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
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HStack(spacing: 14) {
                    Image(systemName: "folder.fill").font(.system(size: 40)).foregroundStyle(.cyan.gradient)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(model.rootURL?.lastPathComponent ?? "Folder").font(.title.bold()).lineLimit(1)
                        Text(model.rootURL?.deletingLastPathComponent().path ?? "")
                            .foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                    }
                    Spacer()
                    Button("Change…", action: chooseFolder)
                }
                Text("What would you like to do?").font(.headline).padding(.top, 6)
                VStack(spacing: 0) {
                    action(.rules, "Sort into folders", "Move files using your rules.", .blue)
                    Divider().padding(.leading, 52)
                    action(.rename, "Rename files", "Make file names consistent.", .orange)
                    Divider().padding(.leading, 52)
                    action(.duplicates, "Find duplicates", "Keep one copy and set the others aside for undo.", .teal)
                    Divider().padding(.leading, 52)
                    action(.goal, "Organize with AI", "Describe how to group your files.", .purple)
                    Divider().padding(.leading, 52)
                    action(.aiRename, "Rename with AI", "Describe the names you want.", .indigo)
                }
                .background(.background.secondary, in: RoundedRectangle(cornerRadius: 12))
                .overlay(RoundedRectangle(cornerRadius: 12).stroke(.quaternary))
                if model.mode == .rename {
                    Picker("Name format", selection: $model.renameCase) {
                        ForEach(RenameCase.allCases) { Text($0.displayName).tag($0) }
                    }.fixedSize()
                }
                if model.mode.usesAI {
                    if model.apiKeyConfigured {
                        AIInstructionFields(model: model, textInputFocused: $textInputFocused)
                    } else {
                        SettingsLink { Label("Add an API key in Settings", systemImage: "key") }
                    }
                }
                HStack {
                    if model.mode == .rules || model.hasUnsavedRules {
                        Button("Edit Rules") { model.page = .rules }
                    }
                    Spacer()
                    Button("Preview Changes") { Task { await model.analyze() } }
                        .buttonStyle(.borderedProminent).controlSize(.large)
                        .disabled(model.connectedEngine == nil || (model.mode.usesAI && (!model.apiKeyConfigured || model.instruction.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)))
                }
            }.frame(maxWidth: 560).padding(.vertical, 24).padding(.horizontal, 16)
                .frame(maxWidth: .infinity)
        }
        .disabled(model.isBusy)
        .overlay { if model.isBusy { ProgressPanel(model: model).frame(maxWidth: 480).background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12)) } }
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

    private var clarificationScreen: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("A little more detail is needed", systemImage: "bubble.left.and.bubble.right")
                .font(.title2.weight(.semibold))
            if let plan = model.activePlan {
                ForEach(Array((plan.questions ?? []).enumerated()), id: \.offset) { index, question in
                    Text(question).font(.body)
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
                Button("Back") { model.closePreview() }.disabled(model.isBusy)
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
                Button { model.closePreview() } label: { Image(systemName: "chevron.left") }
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
        }
    }

    private var reviewFooter: some View {
        VStack(spacing: 10) {
            HStack {
                if model.operationTotal > model.operations.count { Button("Select Page") { model.selectCurrentPage() }
                    .disabled(model.operations.isEmpty || model.isBusy) }
                Button("Select All Changes") { model.selectAllChanges() }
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
            Text("Choose a folder to organize")
                .font(.largeTitle.weight(.semibold))
            Text("Sort files, rename them, or find duplicates. You’ll see a preview before anything changes.")
                .font(.title3)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 510)
            Button("Choose Folder…", systemImage: "folder.badge.plus", action: chooseFolder)
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .keyboardShortcut("o", modifiers: .command)
            Text("Or drop a folder here.")
                .font(.caption)
                .foregroundStyle(.secondary)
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
