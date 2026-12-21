import AppKit
import SortaKit
import SwiftUI

struct RulesScreen: View {
    @ObservedObject var model: WorkspaceModel
    @State private var showYAML = false
    @State private var isLoading = false
    @State private var ruleSheet: RuleSheet?
    @State private var ignoreSheet: IgnoreSheet?
    @State private var pendingRemoval: Removal?
    @State private var resetAction: ResetAction = .discard
    @State private var confirmReset = false
    @State private var editorError: String?
    @FocusState private var yamlFocused: Bool

    private struct RuleSheet: Identifiable {
        let id = UUID()
        let index: Int?
        let originalText: String
        let rule: EditableSortRule
    }

    private struct IgnoreSheet: Identifiable {
        let id = UUID()
        let index: Int?
        let originalText: String
        let pattern: String
    }

    private enum Removal: Identifiable {
        case rule(Int, String)
        case ignore(Int, String)

        var id: String {
            switch self {
            case .rule(let index, _): "rule-\(index)"
            case .ignore(let index, _): "ignore-\(index)"
            }
        }

        var title: String {
            switch self {
            case .rule(_, let name): "Remove rule for “\(name)”?"
            case .ignore(_, let name): "Remove ignore pattern “\(name)”?"
            }
        }
    }

    private enum ResetAction { case discard, reload }

    var body: some View {
        let document = RuleEditorDocument(text: model.configText)
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                heading
                if model.rootURL == nil {
                    ContentUnavailableView("Choose a folder first", systemImage: "folder",
                                           description: Text("Sorta loads the effective rules for the selected folder."))
                        .frame(maxWidth: .infinity)
                } else if model.configDocument == nil {
                    if isLoading {
                        ProgressView("Loading rules…")
                            .frame(maxWidth: .infinity, minHeight: 160)
                    } else {
                        ContentUnavailableView {
                            Label("Rules unavailable", systemImage: "folder.badge.questionmark")
                        } description: {
                            Text("Try loading the rules again.")
                        } actions: {
                            Button("Reload") { reload() }
                        }
                    }
                } else {
                    sourceInfo
                    if showYAML || document == nil {
                        yamlEditor(unsupported: document == nil)
                    } else if let document {
                        visualEditor(document)
                    }
                    validationInfo
                }
            }
            .frame(maxWidth: 740, alignment: .leading)
            .padding(.horizontal, 28)
            .padding(.vertical, 24)
            .frame(maxWidth: .infinity)
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if model.hasUnsavedRules || model.isNewRulesTarget {
                HStack {
                    if model.hasUnsavedRules {
                        Button("Discard Changes") { resetAction = .discard; confirmReset = true }
                    }
                    Spacer()
                    Button(saveTitle) { Task { await model.saveRules() } }
                        .buttonStyle(.borderedProminent).keyboardShortcut("s")
                        .disabled(!model.canSaveRules)
                }.disabled(model.isSavingRules || model.isLoadingRules || isLoading)
                    .accessibilityLabel("Rule changes")
                    .padding(.horizontal, 28).padding(.vertical, 14).background(.bar)
            }
        }
        .task(id: model.rootURL?.path) {
            guard model.rootURL != nil else { return }
            if model.configDocument == nil {
                isLoading = true
                await model.loadRules()
                isLoading = false
            }
            showYAML = RuleEditorDocument(text: model.configText) == nil
        }
        .sheet(item: $ruleSheet) { selection in
            RuleEditSheet(rule: selection.rule, isNew: selection.index == nil) { updated in
                applyRule(selection, updated: updated)
            }
        }
        .sheet(item: $ignoreSheet) { selection in
            IgnoreEditSheet(pattern: selection.pattern, isNew: selection.index == nil) { updated in
                applyIgnore(selection, updated: updated)
            }
        }
        .confirmationDialog(pendingRemoval?.title ?? "Remove item?",
                            isPresented: Binding(get: { pendingRemoval != nil }, set: { if !$0 { pendingRemoval = nil } }),
                            titleVisibility: .visible) {
            if let removal = pendingRemoval {
                Button("Remove", role: .destructive) { remove(removal) }
            }
            Button("Cancel", role: .cancel) { pendingRemoval = nil }
        }
        .alert(resetAction == .discard ? "Discard unsaved changes?" : "Reload rules?",
               isPresented: $confirmReset) {
            Button(resetAction == .discard ? "Discard Changes" : "Reload", role: .destructive) {
                if resetAction == .discard {
                    if let document = model.configDocument { model.configText = document.text }
                    showYAML = RuleEditorDocument(text: model.configText) == nil
                } else {
                    reload()
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Your unsaved edits will be lost.")
        }
        .alert("Couldn’t update rules", isPresented: Binding(
            get: { editorError != nil }, set: { if !$0 { editorError = nil } }
        )) {
            Button("OK", role: .cancel) { editorError = nil }
        } message: {
            Text(editorError ?? "")
        }
        .onChange(of: yamlFocused) { _, focused in
            model.isTextEditingFocus = focused || ruleSheet != nil || ignoreSheet != nil
        }
        .onChange(of: model.ruleEditingScope) { _, _ in
            showYAML = RuleEditorDocument(text: model.configText) == nil
        }
        .onChange(of: ruleSheet != nil || ignoreSheet != nil) { _, editing in
            model.isTextEditingFocus = editing || yamlFocused
        }
        .onDisappear { model.isTextEditingFocus = false }
    }

    private var heading: some View {
        HStack {
            Text("Rules").font(.largeTitle.weight(.semibold))
            Spacer()
            if model.configDocument != nil {
                if showYAML && RuleEditorDocument(text: model.configText) != nil {
                    Button("Show List") { showYAML = false }
                }
                Menu {
                    if !showYAML { Button("Edit YAML…") { showYAML = true } }
                    Button("Check Rules") { Task { await model.validateRules() } }
                    Button("Reload Rules") {
                        if model.hasUnsavedRules { resetAction = .reload; confirmReset = true }
                        else { reload() }
                    }
                } label: { Image(systemName: "ellipsis.circle").font(.title2) }
                .menuStyle(.borderlessButton).fixedSize().accessibilityLabel("More rule options")
                .disabled(isLoading || model.isLoadingRules || model.isSavingRules)
            }
        }
    }

    private var sourceInfo: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack {
                Label(sourceTitle, systemImage: "checkmark.shield")
                    .font(.headline)
                    .help(model.effectiveConfigDocument?.path ?? "Built-in defaults")
                Spacer()
                Picker("Edit rules for", selection: Binding(
                    get: { model.ruleEditingScope },
                    set: { scope in Task { await model.selectRulesScope(scope) } }
                )) {
                    Text("This Folder").tag(RuleEditingScope.folder)
                    Text("Global").tag(RuleEditingScope.global)
                }
                .labelsHidden()
                .pickerStyle(.segmented)
                .frame(width: 190)
                .disabled(model.hasUnsavedRules || model.isSavingRules || model.isLoadingRules)
                .help("Save or discard changes before switching rule scopes.")
            }
            Text(scopeDescription)
                .font(.callout).foregroundStyle(.secondary)
        }
    }

    private var scopeDescription: String {
        if model.ruleEditingScope == .folder {
            return model.isNewRulesTarget
                ? "Saving creates rules for this folder. Inherited rules stay unchanged."
                : "Changes apply to this folder."
        }
        if model.isNewRulesTarget {
            return "Create global rules from the current rules for folders without their own."
        }
        return model.effectiveRuleSource == .folder
            ? "This folder uses its own rules. Global edits apply to folders without their own."
            : "Global edits apply to folders without their own rules."
    }

    private var sourceTitle: String {
        switch model.effectiveRuleSource {
        case .folder: "Using this folder’s rules"
        case .global: "Using global rules"
        case .defaults: "Using built-in defaults"
        case .other: "Using rules from another location"
        case nil: "Effective rules"
        }
    }

    private var saveTitle: String {
        if model.ruleEditingScope == .global {
            return model.isNewRulesTarget ? "Create Global Rules" : "Save Global Rules"
        }
        return model.isNewRulesTarget ? "Save for This Folder" : "Save Folder Rules"
    }

    private func visualEditor(_ document: RuleEditorDocument) -> some View {
        VStack(alignment: .leading, spacing: 24) {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Text("Destinations").font(.title2.weight(.semibold))
                    Spacer()
                    Button {
                        ruleSheet = RuleSheet(index: nil, originalText: model.configText,
                                              rule: EditableSortRule(keywords: [""]))
                    } label: {
                        Label("Add Rule", systemImage: "plus")
                    }
                }
                Text("Match files by name or extension.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                if document.rules.isEmpty {
                    Text("No destinations yet. Add a rule to get started.")
                        .foregroundStyle(.secondary)
                        .padding(12)
                }
                ForEach(Array(document.rules.enumerated()), id: \.offset) { index, rule in
                    ruleRow(rule, index: index, count: document.rules.count)
                }
            }
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Text("Skip these files").font(.title2.weight(.semibold))
                    Spacer()
                    Button {
                        ignoreSheet = IgnoreSheet(index: nil, originalText: model.configText, pattern: "")
                    } label: {
                        Label("Add Pattern", systemImage: "plus")
                    }
                }
                Text("For example, *.tmp skips temporary files.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                if document.ignoredPatterns.isEmpty {
                    Text("No ignore patterns.")
                        .foregroundStyle(.secondary)
                        .padding(12)
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(document.ignoredPatterns.enumerated()), id: \.offset) { index, pattern in
                            HStack(spacing: 10) {
                                Image(systemName: "line.3.horizontal.decrease")
                                    .foregroundStyle(.secondary)
                                    .accessibilityHidden(true)
                                Text(pattern)
                                    .font(.system(.body, design: .monospaced))
                                    .textSelection(.enabled)
                                Spacer()
                                orderButtons(index: index, count: document.ignoredPatterns.count) { to in
                                    changeDocument { $0.moveIgnore(from: index, to: to) }
                                }
                                Button("Edit") {
                                    ignoreSheet = IgnoreSheet(index: index, originalText: model.configText, pattern: pattern)
                                }
                                Menu {
                                    Button("Remove Pattern", role: .destructive) {
                                        pendingRemoval = .ignore(index, pattern)
                                    }
                                } label: {
                                    Image(systemName: "ellipsis.circle")
                                }
                                .menuStyle(.borderlessButton)
                                .fixedSize()
                                .accessibilityLabel("Pattern actions")
                            }
                            .padding(12)
                            if index < document.ignoredPatterns.count - 1 { Divider() }
                        }
                    }
                    .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
                    .overlay(RoundedRectangle(cornerRadius: 10).stroke(.quaternary))
                }
            }
        }
        .disabled(model.isSavingRules || model.isLoadingRules)
    }

    private func ruleRow(_ rule: EditableSortRule, index: Int, count: Int) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: "folder.fill")
                .font(.title3)
                .foregroundStyle(.tint)
                .frame(width: 36, height: 36)
                .background(Color.accentColor.opacity(0.12), in: RoundedRectangle(cornerRadius: 8))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 7) {
                Text(rule.folder).font(.headline).textSelection(.enabled)
                if rule.catchAll {
                    Text("Everything else").font(.caption.weight(.medium)).foregroundStyle(.secondary)
                }
                if !rule.keywords.isEmpty {
                    RuleTokenList(values: rule.keywords)
                }
                if !rule.regularExpressions.isEmpty {
                    Text("Regular expressions: " + rule.regularExpressions.joined(separator: ", "))
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                }
                if rule.matchAll || rule.priority != 0 {
                    Text([rule.matchAll ? "Match all" : nil,
                          rule.priority != 0 ? "Priority \(rule.priority)" : nil].compactMap { $0 }.joined(separator: " · "))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            Spacer(minLength: 4)
            VStack(alignment: .trailing, spacing: 7) {
                Button("Edit") {
                    ruleSheet = RuleSheet(index: index, originalText: model.configText, rule: rule)
                }
                HStack(spacing: 5) {
                    orderButtons(index: index, count: count) { to in
                        changeDocument { $0.moveRule(from: index, to: to) }
                    }
                    Menu {
                        Button("Remove Rule", role: .destructive) { pendingRemoval = .rule(index, rule.folder) }
                    } label: {
                        Image(systemName: "ellipsis.circle")
                    }
                    .menuStyle(.borderlessButton)
                    .fixedSize()
                    .accessibilityLabel("Rule actions")
                }
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 11))
        .overlay(RoundedRectangle(cornerRadius: 11).stroke(.quaternary))
    }

    private func orderButtons(index: Int, count: Int, move: @escaping (Int) -> Void) -> some View {
        HStack(spacing: 3) {
            Button { move(index - 1) } label: { Image(systemName: "chevron.up") }
                .disabled(index == 0)
                .accessibilityLabel("Move up")
                .help("Move up")
            Button { move(index + 1) } label: { Image(systemName: "chevron.down") }
                .disabled(index >= count - 1)
                .accessibilityLabel("Move down")
                .help("Move down")
        }
        .buttonStyle(.borderless)
    }

    private func yamlEditor(unsupported: Bool) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("YAML Configuration").font(.title2.weight(.semibold))
            Text(unsupported
                 ? "This configuration uses YAML the visual editor can’t safely rewrite. You can edit it here."
                 : "Edit the complete configuration, including comments and formatting.")
                .font(.callout)
                .foregroundStyle(.secondary)
            TextEditor(text: $model.configText)
                .font(.system(.body, design: .monospaced))
                .scrollContentBackground(.hidden)
                .frame(minHeight: 360)
                .padding(8)
                .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 8))
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(.quaternary))
                .accessibilityLabel("Raw YAML rules editor")
                .focused($yamlFocused)
                .disabled(model.isSavingRules || model.isLoadingRules)
        }
    }

    @ViewBuilder
    private var validationInfo: some View {
        if model.hasUnsavedRules {
            Label("Unsaved changes", systemImage: "circle.dotted")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        if let validation = model.configValidation, validation.text == model.configText {
            if validation.valid == false {
                Label(validation.errors?.joined(separator: "\n") ?? "Rules need attention.", systemImage: "exclamationmark.triangle")
                    .font(.callout)
                    .foregroundStyle(.orange)
            }
            if let warnings = validation.warnings, !warnings.isEmpty {
                Label(warnings.joined(separator: "\n"), systemImage: "exclamationmark.triangle")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
        }
    }

    private func reload() {
        isLoading = true
        Task {
            await model.loadRules(discardChanges: true)
            isLoading = false
            showYAML = RuleEditorDocument(text: model.configText) == nil
        }
    }

    private func changeDocument(_ change: (inout RuleEditorDocument) -> Bool) {
        guard var document = RuleEditorDocument(text: model.configText), change(&document) else {
            editorError = "The visual editor couldn’t safely apply this change. You can edit the YAML directly."
            return
        }
        model.configText = document.text
    }

    private func applyRule(_ selection: RuleSheet, updated: EditableSortRule) {
        guard selection.originalText == model.configText else {
            editorError = "The configuration changed while this rule was open. Reopen it and try again."
            return
        }
        changeDocument { document in
            if let index = selection.index { return document.updateRule(at: index, with: updated) }
            return document.appendRule(updated)
        }
    }

    private func applyIgnore(_ selection: IgnoreSheet, updated: String) {
        guard selection.originalText == model.configText else {
            editorError = "The configuration changed while this pattern was open. Reopen it and try again."
            return
        }
        changeDocument { document in
            if let index = selection.index { return document.updateIgnore(at: index, with: updated) }
            return document.appendIgnore(updated)
        }
    }

    private func remove(_ removal: Removal) {
        pendingRemoval = nil
        changeDocument { document in
            switch removal {
            case .rule(let index, _): document.removeRule(at: index)
            case .ignore(let index, _): document.removeIgnore(at: index)
            }
        }
    }
}

private struct RuleTokenList: View {
    let values: [String]
    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 5) {
                ForEach(Array(values.enumerated()), id: \.offset) { _, value in token(value) }
            }
            VStack(alignment: .leading, spacing: 4) {
                ForEach(Array(values.enumerated()), id: \.offset) { _, value in token(value) }
            }
        }
    }

    private func token(_ value: String) -> some View {
        Text(value)
            .font(.caption.monospaced())
            .padding(.horizontal, 7)
            .padding(.vertical, 3)
            .background(Color.secondary.opacity(0.12), in: Capsule())
            .textSelection(.enabled)
    }
}

private struct RuleEditSheet: View {
    @Environment(\.dismiss) private var dismiss
    @State private var rule: EditableSortRule
    @State private var expanded = false
    private let originalRule: EditableSortRule
    let isNew: Bool
    let save: (EditableSortRule) -> Void

    init(rule: EditableSortRule, isNew: Bool, save: @escaping (EditableSortRule) -> Void) {
        _rule = State(initialValue: rule)
        self.originalRule = rule
        self.isNew = isNew
        self.save = save
    }

    private var cleaned: EditableSortRule {
        var result = rule
        if rule.folder != originalRule.folder {
            result.folder = rule.folder.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if rule.keywords != originalRule.keywords {
            result.keywords = rule.keywords.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        }
        if rule.regularExpressions != originalRule.regularExpressions {
            result.regularExpressions = rule.regularExpressions.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        }
        return result
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(isNew ? "Add Rule" : "Edit Rule")
                .font(.title2.weight(.semibold))
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Destination folder").font(.callout.weight(.medium))
                        TextField("Documents", text: $rule.folder)
                            .textFieldStyle(.roundedBorder)
                        Text("Use a relative path for nested folders.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    valueFields("Keywords", placeholder: ".pdf or invoice", values: $rule.keywords)
                    Toggle("Match every file", isOn: $rule.catchAll)
                    DisclosureGroup("Advanced matching", isExpanded: $expanded) {
                        VStack(alignment: .leading, spacing: 12) {
                            valueFields("Regular expressions", placeholder: "Expression", values: $rule.regularExpressions)
                            Toggle("Require all matchers", isOn: $rule.matchAll)
                            HStack {
                                Text("Priority").help("Higher priorities win. At equal priority, specific rules beat a catch-all. Later rules win other ties.")
                                TextField("0", value: $rule.priority, format: .number)
                                    .textFieldStyle(.roundedBorder)
                                    .frame(width: 76)
                            }
                        }
                        .padding(.top, 8)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button(isNew ? "Add Rule" : "Done") {
                    save(cleaned)
                    dismiss()
                }
                .keyboardShortcut(.defaultAction)
                .buttonStyle(.borderedProminent)
                .disabled(cleaned.folder.isEmpty || (!cleaned.catchAll && cleaned.keywords.isEmpty && cleaned.regularExpressions.isEmpty))
            }
        }
        .padding(24)
        .frame(width: 460, height: 470)
    }

    private func valueFields(_ title: String, placeholder: String, values: Binding<[String]>) -> some View {
        VStack(alignment: .leading, spacing: 7) {
            Text(title).font(.callout.weight(.medium))
            ForEach(values.wrappedValue.indices, id: \.self) { index in
                HStack {
                    TextField(placeholder, text: values[index]).textFieldStyle(.roundedBorder)
                    Button {
                        values.wrappedValue.remove(at: index)
                    } label: {
                        Image(systemName: "minus.circle")
                    }
                    .buttonStyle(.borderless)
                    .accessibilityLabel("Remove value")
                }
            }
            Button {
                values.wrappedValue.append("")
            } label: {
                Label("Add Value", systemImage: "plus")
            }
            .buttonStyle(.borderless)
        }
    }
}

private struct IgnoreEditSheet: View {
    @Environment(\.dismiss) private var dismiss
    @State var pattern: String
    let isNew: Bool
    let save: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(isNew ? "Add Ignore Pattern" : "Edit Ignore Pattern")
                .font(.title2.weight(.semibold))
            TextField("Pattern, for example *.tmp", text: $pattern)
                .textFieldStyle(.roundedBorder)
                .font(.system(.body, design: .monospaced))
            Text("Use ! before a pattern to include a previously excluded file.")
                .font(.caption).foregroundStyle(.secondary)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button(isNew ? "Add Pattern" : "Done") {
                    save(pattern.trimmingCharacters(in: .whitespacesAndNewlines))
                    dismiss()
                }
                .keyboardShortcut(.defaultAction)
                .buttonStyle(.borderedProminent)
                .disabled(pattern.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(24)
        .frame(width: 400)
    }
}
