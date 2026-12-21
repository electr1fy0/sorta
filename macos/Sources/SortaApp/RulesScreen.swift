import AppKit
import SortaKit
import SwiftUI

struct RulesScreen: View {
    @ObservedObject var model: WorkspaceModel
    @State private var showYAML = false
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
            VStack(alignment: .leading, spacing: 26) {
                if model.configDocument == nil {
                    if model.isLoadingRules {
                        ProgressView("Loading rules…")
                            .frame(maxWidth: .infinity, minHeight: 180)
                    } else {
                        ContentUnavailableView {
                            Label("Rules unavailable", systemImage: "doc.text")
                        } description: {
                            Text("The rules couldn’t be loaded.")
                        } actions: {
                            Button("Try Again") {
                                Task { await model.openRules(model.ruleEditingScope) }
                            }
                        }
                    }
                } else {
                    if model.isNewRulesTarget || model.ruleEditingScope == .global {
                        Label(newTargetDescription, systemImage: "info.circle")
                            .font(.callout)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if showYAML || document == nil {
                        yamlEditor(unsupported: document == nil)
                    } else if let document {
                        visualEditor(document)
                    }
                    validationInfo
                }
            }
            .frame(maxWidth: 700, alignment: .leading)
            .padding(.horizontal, 24)
            .padding(.vertical, 22)
            .frame(maxWidth: .infinity)
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if model.hasUnsavedRules || model.isNewRulesTarget {
                HStack(spacing: 12) {
                    if model.hasUnsavedRules {
                        Label("Unsaved changes", systemImage: "circle.fill")
                            .font(.callout)
                            .foregroundStyle(.secondary)
                        Button("Discard") { resetAction = .discard; confirmReset = true }
                    }
                    Spacer()
                    Button(saveTitle) { Task { await model.saveRules() } }
                        .buttonStyle(.borderedProminent)
                        .keyboardShortcut("s")
                        .disabled(!model.canSaveRules)
                }
                .disabled(model.isSavingRules || model.isLoadingRules)
                .padding(.horizontal, 24)
                .padding(.vertical, 12)
                .background(.bar)
                .overlay(alignment: .top) { Divider() }
                .accessibilityLabel("Rule changes")
            }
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
                    showYAML = false
                } else {
                    reload(discardChanges: true)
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
        .onChange(of: model.ruleEditingScope) { _, _ in showYAML = false }
        .onChange(of: ruleSheet != nil || ignoreSheet != nil) { _, editing in
            model.isTextEditingFocus = editing || yamlFocused
        }
        .onDisappear { model.isTextEditingFocus = false }
    }

    private var newTargetDescription: String {
        if model.ruleEditingScope == .global {
            return "These defaults apply to every folder without its own rules."
        }
        return "Using inherited rules. Save a copy to customize this folder."
    }

    private var saveTitle: String {
        if model.ruleEditingScope == .global {
            return model.isNewRulesTarget ? "Create Global Rules" : "Save Global Rules"
        }
        return model.isNewRulesTarget ? "Save for This Folder" : "Save Folder Rules"
    }

    private var moreOptions: some View {
        Menu {
            Button(showYAML ? "Show Rule List" : "Edit YAML…") { showYAML.toggle() }
                .disabled(RuleEditorDocument(text: model.configText) == nil)
            Button("Check Rules") { Task { await model.validateRules() } }
            Divider()
            Button("Reload Rules") {
                if model.hasUnsavedRules { resetAction = .reload; confirmReset = true }
                else { reload(discardChanges: false) }
            }
        } label: {
            Image(systemName: "ellipsis")
                .frame(width: 22, height: 22)
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel("More rule options")
        .help("More rule options")
        .disabled(model.isLoadingRules || model.isSavingRules)
    }

    private func visualEditor(_ document: RuleEditorDocument) -> some View {
        VStack(alignment: .leading, spacing: 26) {
            VStack(alignment: .leading, spacing: 10) {
                HStack(alignment: .center, spacing: 10) {
                    Text("Destinations").font(.title3.weight(.semibold))
                    Spacer()
                    moreOptions
                    Button {
                        ruleSheet = RuleSheet(index: nil, originalText: model.configText,
                                              rule: EditableSortRule(keywords: [""]))
                    } label: {
                        Label("Add Rule", systemImage: "plus")
                    }
                    .controlSize(.small)
                }
                Text("Move matching files into these folders.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                if document.rules.isEmpty {
                    emptyGroup("No destination rules yet.")
                } else {
                    groupedRows {
                        ForEach(Array(document.rules.enumerated()), id: \.offset) { index, rule in
                            RuleListRow(icon: "folder", title: rule.folder,
                                        summary: matchSummary(rule)) {
                                ruleSheet = RuleSheet(index: index, originalText: model.configText, rule: rule)
                            } actions: {
                                Button("Edit Rule…") {
                                    ruleSheet = RuleSheet(index: index, originalText: model.configText, rule: rule)
                                }
                                Button("Move Up") {
                                    changeDocument { $0.moveRule(from: index, to: index - 1) }
                                }.disabled(index == 0)
                                Button("Move Down") {
                                    changeDocument { $0.moveRule(from: index, to: index + 1) }
                                }.disabled(index == document.rules.count - 1)
                                Divider()
                                Button("Remove Rule", role: .destructive) {
                                    pendingRemoval = .rule(index, rule.folder)
                                }
                            }
                            if index < document.rules.count - 1 { rowDivider }
                        }
                    }
                }
            }
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 10) {
                    Text("Skip Files").font(.title3.weight(.semibold))
                    Spacer()
                    Button {
                        ignoreSheet = IgnoreSheet(index: nil, originalText: model.configText, pattern: "")
                    } label: {
                        Label("Add Pattern", systemImage: "plus")
                    }
                    .controlSize(.small)
                }
                Text("Ignore patterns are checked in order. Prefix a pattern with ! to include it again.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                if document.ignoredPatterns.isEmpty {
                    emptyGroup("No ignore patterns.")
                } else {
                    groupedRows {
                        ForEach(Array(document.ignoredPatterns.enumerated()), id: \.offset) { index, pattern in
                            RuleListRow(icon: "line.3.horizontal.decrease", title: pattern, summary: nil,
                                        monospaced: true) {
                                ignoreSheet = IgnoreSheet(index: index, originalText: model.configText, pattern: pattern)
                            } actions: {
                                Button("Edit Pattern…") {
                                    ignoreSheet = IgnoreSheet(index: index, originalText: model.configText, pattern: pattern)
                                }
                                Button("Move Up") {
                                    changeDocument { $0.moveIgnore(from: index, to: index - 1) }
                                }.disabled(index == 0)
                                Button("Move Down") {
                                    changeDocument { $0.moveIgnore(from: index, to: index + 1) }
                                }.disabled(index == document.ignoredPatterns.count - 1)
                                Divider()
                                Button("Remove Pattern", role: .destructive) {
                                    pendingRemoval = .ignore(index, pattern)
                                }
                            }
                            if index < document.ignoredPatterns.count - 1 { rowDivider }
                        }
                    }
                }
            }
        }
        .disabled(model.isSavingRules || model.isLoadingRules)
    }

    private func groupedRows<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        VStack(spacing: 0, content: content)
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 9))
            .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(.quaternary, lineWidth: 1))
    }

    private var rowDivider: some View {
        Divider().padding(.leading, 42)
    }

    private func emptyGroup(_ title: String) -> some View {
        Text(title)
            .font(.callout)
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
            .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 9))
            .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(.quaternary, lineWidth: 1))
    }

    private func matchSummary(_ rule: EditableSortRule) -> String {
        func describe(_ value: String) -> String {
            let negated = value.hasPrefix("!")
            let raw = negated ? String(value.dropFirst()).trimmingCharacters(in: .whitespaces) : value
            let description: String
            if raw == "*" {
                description = "All files"
            } else if raw.hasPrefix("regex(") && raw.hasSuffix(")") {
                description = "Name matches \(raw.dropFirst(6).dropLast())"
            } else if raw.hasPrefix(".") {
                description = "Extension \(raw)"
            } else {
                description = "Name contains “\(raw)”"
            }
            return negated ? "Not: \(description)" : description
        }
        var conditions = rule.keywords.filter { !$0.isEmpty }.map(describe)
        conditions += rule.regularExpressions.map { "Name matches \($0)" }
        let summary: String
        if rule.catchAll && (!rule.matchAll || conditions.isEmpty) {
            summary = "All files"
        } else if conditions.isEmpty {
            summary = "No match conditions"
        } else if conditions.count == 1 {
            summary = conditions[0]
        } else {
            summary = (rule.matchAll ? "All of: " : "Any of: ") + conditions.joined(separator: " · ")
        }
        return rule.priority == 0 ? summary : summary + " · Priority \(rule.priority)"
    }

    private func yamlEditor(unsupported: Bool) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("YAML Configuration").font(.title3.weight(.semibold))
                Spacer()
                moreOptions
                if !unsupported {
                    Button("Show Rule List") { showYAML = false }.controlSize(.small)
                }
            }
            Text(unsupported
                 ? "This configuration uses YAML the visual editor can’t safely rewrite. Edit it directly here."
                 : "Edit the complete configuration, including comments and formatting.")
                .font(.callout)
                .foregroundStyle(.secondary)
            TextEditor(text: $model.configText)
                .font(.system(.body, design: .monospaced))
                .scrollContentBackground(.hidden)
                .frame(minHeight: 360)
                .padding(8)
                .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 8))
                .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(.quaternary))
                .accessibilityLabel("Raw YAML rules editor")
                .focused($yamlFocused)
                .disabled(model.isSavingRules || model.isLoadingRules)
        }
    }

    @ViewBuilder
    private var validationInfo: some View {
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

    private func reload(discardChanges: Bool) {
        Task {
            await model.loadRules(discardChanges: discardChanges)
            showYAML = false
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

private struct RuleListRow<Actions: View>: View {
    let icon: String
    let title: String
    let summary: String?
    var monospaced = false
    let edit: () -> Void
    @ViewBuilder let actions: () -> Actions
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 6) {
            Button(action: edit) {
                HStack(alignment: .center, spacing: 10) {
                    Image(systemName: icon)
                        .font(.system(size: 16))
                        .foregroundStyle(.secondary)
                        .frame(width: 22)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(title)
                            .font(monospaced ? .system(.body, design: .monospaced).weight(.medium) : .body.weight(.medium))
                            .foregroundStyle(.primary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        if let summary {
                            Text(summary)
                                .font(.callout)
                                .foregroundStyle(.secondary)
                                .lineLimit(2)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    Spacer(minLength: 0)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Edit \(title)")
            .help("Edit \(title)")
            Menu {
                actions()
            } label: {
                Image(systemName: "ellipsis")
                    .foregroundStyle(.secondary)
                    .frame(width: 25, height: 24)
                    .contentShape(Rectangle())
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
            .accessibilityLabel("Actions for \(title)")
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 9)
        .frame(minHeight: 42)
        .background(hovering ? Color.primary.opacity(0.045) : .clear)
        .onHover { hovering = $0 }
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
        VStack(spacing: 0) {
            HStack {
                Text(isNew ? "Add Rule" : "Edit Rule").font(.title2.weight(.semibold))
                Spacer()
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 16)
            Divider()
            Form {
                Section {
                    TextField("Folder", text: $rule.folder, prompt: Text("Documents"))
                } header: {
                    Text("Destination")
                } footer: {
                    Text("Use a relative path for nested folders.")
                }
                Section {
                    valueFields("Name or extension", placeholder: ".pdf or invoice", values: $rule.keywords)
                    Toggle("Match all files", isOn: $rule.catchAll)
                } header: {
                    Text("Match Files")
                }
                Section {
                    DisclosureGroup("Advanced matching", isExpanded: $expanded) {
                        valueFields("Regular expressions", placeholder: "Expression", values: $rule.regularExpressions)
                        Toggle("Require all conditions", isOn: $rule.matchAll)
                        LabeledContent("Priority") {
                            TextField("0", value: $rule.priority, format: .number)
                                .frame(width: 70)
                                .multilineTextAlignment(.trailing)
                        }
                        Text("Higher priorities win. Later rules break ties between specific matches.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
            }
            .formStyle(.grouped)
            Divider()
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
            .padding(16)
        }
        .frame(width: 480, height: 460)
    }

    private func valueFields(_ title: String, placeholder: String, values: Binding<[String]>) -> some View {
        VStack(alignment: .leading, spacing: 7) {
            Text(title).font(.callout).foregroundStyle(.secondary)
            ForEach(values.wrappedValue.indices, id: \.self) { index in
                HStack {
                    TextField(placeholder, text: values[index])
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
        VStack(spacing: 0) {
            HStack {
                Text(isNew ? "Add Ignore Pattern" : "Edit Ignore Pattern")
                    .font(.title2.weight(.semibold))
                Spacer()
            }
            .padding(20)
            Divider()
            Form {
                Section {
                    TextField("Pattern", text: $pattern, prompt: Text("*.tmp"))
                        .font(.system(.body, design: .monospaced))
                } footer: {
                    Text("Prefix a pattern with ! to include a previously excluded file.")
                }
            }
            .formStyle(.grouped)
            Divider()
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
            .padding(16)
        }
        .frame(width: 420, height: 230)
    }
}
