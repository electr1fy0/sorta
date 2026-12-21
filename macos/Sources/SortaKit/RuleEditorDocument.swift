import Foundation

/// The fields understood by the visual rules editor.
public struct EditableSortRule: Equatable, Sendable {
    public var folder: String
    public var keywords: [String]
    public var regularExpressions: [String]
    public var priority: Int
    public var matchAll: Bool
    public var catchAll: Bool

    public init(folder: String = "", keywords: [String] = [], regularExpressions: [String] = [],
                priority: Int = 0, matchAll: Bool = false, catchAll: Bool = false) {
        self.folder = folder
        self.keywords = keywords
        self.regularExpressions = regularExpressions
        self.priority = priority
        self.matchAll = matchAll
        self.catchAll = catchAll
    }
}

/// A source-preserving editor for the common YAML forms used by Sorta.
///
/// This deliberately accepts a subset of YAML. An unrecognized document remains
/// available in the raw editor, where the engine validates it without rewriting it.
public struct RuleEditorDocument: Sendable {
    private struct Field: Sendable {
        let range: Range<Int>
    }

    private struct RuleBlock: Sendable {
        let range: Range<Int>
        let fields: [String: Field]
        let rule: EditableSortRule
    }

    private struct Layout: Sendable {
        let rulesHeader: Int
        let rulesInline: Bool
        let blocks: [RuleBlock]
        let ignoreHeader: Int?
        let ignoreInline: Bool
        let ignoreLines: [Int]
        let ignored: [String]
    }

    public private(set) var text: String
    private var lines: [String]
    private let newline: String
    private var layout: Layout

    public var rules: [EditableSortRule] { layout.blocks.map(\.rule) }
    public var ignoredPatterns: [String] { layout.ignored }

    public init?(text: String) {
        let normalized = text.replacingOccurrences(of: "\r\n", with: "\n")
        let usesCRLF = text.contains("\r\n")
        guard !normalized.contains("\r"), !usesCRLF || !text.replacingOccurrences(of: "\r\n", with: "").contains("\n") else { return nil }
        let lines = normalized.components(separatedBy: "\n")
        guard let layout = Self.parse(lines) else { return nil }
        self.text = text
        self.lines = lines
        self.newline = usesCRLF ? "\r\n" : "\n"
        self.layout = layout
    }

    @discardableResult
    public mutating func updateRule(at index: Int, with rule: EditableSortRule) -> Bool {
        guard layout.blocks.indices.contains(index) else { return false }
        let block = layout.blocks[index]
        let old = block.rule
        guard old != rule else { return true }
        let changes: [(String, String, Bool)] = [
            ("folder", Self.quote(rule.folder), old.folder != rule.folder),
            ("keywords", Self.list(rule.keywords), old.keywords != rule.keywords),
            ("regex", Self.list(rule.regularExpressions), old.regularExpressions != rule.regularExpressions),
            ("priority", String(rule.priority), old.priority != rule.priority),
            ("match", rule.matchAll ? "all" : "any", old.matchAll != rule.matchAll),
            ("catch_all", rule.catchAll ? "true" : "false", old.catchAll != rule.catchAll),
        ]
        var edited = lines
        let changedFields = changes.filter { $0.2 }
        let existing = changedFields.compactMap { change -> (Range<Int>, String)? in
            guard let field = block.fields[change.0] else { return nil }
            return (field.range, change.1)
        }.sorted { $0.0.lowerBound > $1.0.lowerBound }
        for (range, value) in existing {
            guard let first = Self.replacingValue(in: edited[range.lowerBound], with: value) else { return false }
            let comments = Self.comments(in: Array(edited[range].dropFirst()), indent: "      ")
            edited.replaceSubrange(range, with: [first] + comments)
        }
        let missing = changedFields.filter { block.fields[$0.0] == nil }
        if !missing.isEmpty {
            let delta = edited.count - lines.count
            let insertion = block.range.upperBound + delta
            edited.insert(contentsOf: missing.map { "    \($0.0): \($0.1)" }, at: insertion)
        }
        return commit(edited) { $0.rules[index] == rule }
    }

    @discardableResult
    public mutating func appendRule(_ rule: EditableSortRule) -> Bool {
        var edited = lines
        if layout.rulesInline {
            guard let header = Self.replacingValue(in: edited[layout.rulesHeader], with: nil) else { return false }
            edited[layout.rulesHeader] = header
        }
        let insertion = layout.blocks.last?.range.upperBound ?? (layout.rulesHeader + 1)
        var added = layout.blocks.isEmpty ? [] : [""]
        added += Self.ruleLines(rule)
        edited.insert(contentsOf: added, at: insertion)
        let expected = rules + [rule]
        return commit(edited) { $0.rules == expected }
    }

    @discardableResult
    public mutating func removeRule(at index: Int) -> Bool {
        guard layout.blocks.indices.contains(index) else { return false }
        var edited = lines
        let range = layout.blocks[index].range
        edited.replaceSubrange(range, with: Self.comments(in: Array(edited[range]), indent: "  "))
        if layout.blocks.count == 1 {
            guard let header = Self.replacingValue(in: edited[layout.rulesHeader], with: "[]") else { return false }
            edited[layout.rulesHeader] = header
        }
        var expected = rules
        expected.remove(at: index)
        return commit(edited) { $0.rules == expected }
    }

    @discardableResult
    public mutating func moveRule(from: Int, to: Int) -> Bool {
        guard layout.blocks.indices.contains(from), layout.blocks.indices.contains(to) else { return false }
        if from == to { return true }
        var pieces = layout.blocks.map { Array(lines[$0.range]) }
        pieces.insert(pieces.remove(at: from), at: to)
        var edited = lines
        let range = layout.blocks[0].range.lowerBound..<layout.blocks[layout.blocks.count - 1].range.upperBound
        edited.replaceSubrange(range, with: pieces.flatMap { $0 })
        var expected = rules
        expected.insert(expected.remove(at: from), at: to)
        return commit(edited) { $0.rules == expected }
    }

    @discardableResult
    public mutating func updateIgnore(at index: Int, with pattern: String) -> Bool {
        guard layout.ignored.indices.contains(index) else { return false }
        var expected = layout.ignored
        expected[index] = pattern
        var edited = lines
        if layout.ignoreInline, let header = layout.ignoreHeader {
            guard let line = Self.replacingValue(in: edited[header], with: Self.list(expected)) else { return false }
            edited[header] = line
        } else {
            let lineIndex = layout.ignoreLines[index]
            guard let parts = Self.splitComment(edited[lineIndex]) else { return false }
            edited[lineIndex] = "  - " + Self.quote(pattern) + Self.commentSuffix(parts.comment)
        }
        return commit(edited) { $0.ignoredPatterns == expected }
    }

    @discardableResult
    public mutating func appendIgnore(_ pattern: String) -> Bool {
        let expected = ignoredPatterns + [pattern]
        var edited = lines
        if let header = layout.ignoreHeader {
            if layout.ignoreInline {
                guard let line = Self.replacingValue(in: edited[header], with: Self.list(expected)) else { return false }
                edited[header] = line
            } else {
                let insertion = (layout.ignoreLines.last ?? header) + 1
                edited.insert("  - " + Self.quote(pattern), at: insertion)
            }
        } else {
            let insertion = edited.last == "" ? edited.count - 1 : edited.count
            let blank = insertion > 0 && edited[insertion - 1] != "" ? [""] : []
            edited.insert(contentsOf: blank + ["ignore:", "  - " + Self.quote(pattern)], at: insertion)
        }
        return commit(edited) { $0.ignoredPatterns == expected }
    }

    @discardableResult
    public mutating func removeIgnore(at index: Int) -> Bool {
        guard layout.ignored.indices.contains(index), let header = layout.ignoreHeader else { return false }
        var expected = ignoredPatterns
        expected.remove(at: index)
        var edited = lines
        if layout.ignoreInline {
            guard let line = Self.replacingValue(in: edited[header], with: Self.list(expected)) else { return false }
            edited[header] = line
        } else {
            let lineIndex = layout.ignoreLines[index]
            let comments = Self.comments(in: [edited[lineIndex]], indent: "  ")
            edited.replaceSubrange(lineIndex...lineIndex, with: comments)
            if expected.isEmpty {
                guard let line = Self.replacingValue(in: edited[header], with: "[]") else { return false }
                edited[header] = line
            }
        }
        return commit(edited) { $0.ignoredPatterns == expected }
    }

    @discardableResult
    public mutating func moveIgnore(from: Int, to: Int) -> Bool {
        guard ignoredPatterns.indices.contains(from), ignoredPatterns.indices.contains(to),
              let header = layout.ignoreHeader else { return false }
        if from == to { return true }
        var expected = ignoredPatterns
        expected.insert(expected.remove(at: from), at: to)
        var edited = lines
        if layout.ignoreInline {
            guard let line = Self.replacingValue(in: edited[header], with: Self.list(expected)) else { return false }
            edited[header] = line
        } else {
            var items = layout.ignoreLines.map { edited[$0] }
            items.insert(items.remove(at: from), at: to)
            for (index, lineIndex) in layout.ignoreLines.enumerated() { edited[lineIndex] = items[index] }
        }
        return commit(edited) { $0.ignoredPatterns == expected }
    }

    private mutating func commit(_ edited: [String], checking: (RuleEditorDocument) -> Bool) -> Bool {
        let candidateText = edited.joined(separator: newline)
        guard let candidate = RuleEditorDocument(text: candidateText), checking(candidate) else { return false }
        self = candidate
        return true
    }

    private static func parse(_ lines: [String]) -> Layout? {
        guard !lines.contains(where: { $0.contains("\t") }) else { return nil }
        var headers: [(index: Int, key: String, value: String)] = []
        for (index, line) in lines.enumerated() where !trivia(line) && !line.hasPrefix(" ") {
            guard let pair = keyValue(line), ["rules", "ignore"].contains(pair.key),
                  !headers.contains(where: { $0.key == pair.key }) else { return nil }
            headers.append((index, pair.key, pair.value))
        }
        guard let firstHeader = headers.first,
              lines[..<firstHeader.index].allSatisfy(trivia),
              let rulesHeader = headers.first(where: { $0.key == "rules" }) else { return nil }
        func end(after index: Int) -> Int { headers.first(where: { $0.index > index })?.index ?? lines.count }
        let rulesEnd = end(after: rulesHeader.index)
        let rulesInline = rulesHeader.value == "[]"
        guard rulesHeader.value.isEmpty || rulesInline else { return nil }
        let meaningful = ((rulesHeader.index + 1)..<rulesEnd).filter { !trivia(lines[$0]) }
        if rulesInline && !meaningful.isEmpty { return nil }
        let starts = meaningful.filter { lines[$0].hasPrefix("  - ") }
        guard meaningful.isEmpty || starts.first == meaningful.first else { return nil }
        var boundaries: [Int] = []
        for start in starts {
            var boundary = start
            while boundary > rulesHeader.index + 1 && trivia(lines[boundary - 1]) { boundary -= 1 }
            boundaries.append(boundary)
        }
        var lastEnd = rulesEnd
        while lastEnd > rulesHeader.index + 1 && trivia(lines[lastEnd - 1]) { lastEnd -= 1 }
        var blocks: [RuleBlock] = []
        for (position, start) in starts.enumerated() {
            let upper = position + 1 < boundaries.count ? boundaries[position + 1] : lastEnd
            guard start < upper, let block = parseRule(lines, range: boundaries[position]..<upper, first: start) else { return nil }
            blocks.append(block)
        }
        if starts.isEmpty && !meaningful.isEmpty { return nil }

        let ignore = headers.first(where: { $0.key == "ignore" })
        var ignoreInline = false
        var ignoreLines: [Int] = []
        var ignored: [String] = []
        if let ignore {
            let content = ((ignore.index + 1)..<end(after: ignore.index)).filter { !trivia(lines[$0]) }
            if !ignore.value.isEmpty {
                guard content.isEmpty, let values = parseList(ignore.value) else { return nil }
                ignoreInline = true
                ignored = values
            } else {
                for index in content {
                    guard lines[index].hasPrefix("  - "),
                          let parts = splitComment(String(lines[index].dropFirst(4))),
                          let value = scalar(parts.code) else { return nil }
                    ignoreLines.append(index)
                    ignored.append(value)
                }
            }
        }
        return Layout(rulesHeader: rulesHeader.index, rulesInline: rulesInline, blocks: blocks,
                      ignoreHeader: ignore?.index, ignoreInline: ignoreInline, ignoreLines: ignoreLines, ignored: ignored)
    }

    private static func parseRule(_ lines: [String], range: Range<Int>, first: Int) -> RuleBlock? {
        var rule = EditableSortRule()
        var fields: [String: Field] = [:]
        var index = first
        while index < range.upperBound {
            let line = lines[index]
            if trivia(line) { index += 1; continue }
            let body: String
            if index == first && line.hasPrefix("  - ") { body = String(line.dropFirst(4)) }
            else if line.hasPrefix("    ") { body = String(line.dropFirst(4)) }
            else { return nil }
            guard let pair = keyValue(body),
                  ["folder", "keywords", "regex", "priority", "match", "catch_all"].contains(pair.key),
                  fields[pair.key] == nil else { return nil }
            var fieldEnd = index + 1
            if pair.key == "keywords" || pair.key == "regex" {
                let values: [String]
                if pair.value.isEmpty {
                    var result: [String] = []
                    var next = index + 1
                    while next < range.upperBound {
                        if trivia(lines[next]) { next += 1; continue }
                        guard lines[next].hasPrefix("      - ") else { break }
                        guard let parts = splitComment(String(lines[next].dropFirst(8))),
                              let value = scalar(parts.code) else { return nil }
                        result.append(value)
                        fieldEnd = next + 1
                        next += 1
                    }
                    values = result
                } else {
                    guard let result = parseList(pair.value) else { return nil }
                    values = result
                }
                if pair.key == "keywords" { rule.keywords = values }
                else { rule.regularExpressions = values }
            } else {
                switch pair.key {
                case "folder":
                    guard let value = scalar(pair.value) else { return nil }
                    rule.folder = value
                case "priority":
                    guard let value = Int(pair.value), String(value) == pair.value else { return nil }
                    rule.priority = value
                case "match":
                    guard let value = scalar(pair.value), ["all", "any"].contains(value.lowercased()) else { return nil }
                    rule.matchAll = value.lowercased() == "all"
                case "catch_all":
                    guard ["true", "false"].contains(pair.value.lowercased()) else { return nil }
                    rule.catchAll = pair.value.lowercased() == "true"
                default: return nil
                }
            }
            fields[pair.key] = Field(range: index..<fieldEnd)
            index = fieldEnd
        }
        guard fields["folder"] != nil else { return nil }
        return RuleBlock(range: range, fields: fields, rule: rule)
    }

    private static func ruleLines(_ rule: EditableSortRule) -> [String] {
        var result = ["  - folder: " + quote(rule.folder)]
        if !rule.keywords.isEmpty { result.append("    keywords: " + list(rule.keywords)) }
        if !rule.regularExpressions.isEmpty { result.append("    regex: " + list(rule.regularExpressions)) }
        if rule.priority != 0 { result.append("    priority: \(rule.priority)") }
        if rule.matchAll { result.append("    match: all") }
        if rule.catchAll { result.append("    catch_all: true") }
        return result
    }

    private static func trivia(_ line: String) -> Bool {
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        return trimmed.isEmpty || trimmed.hasPrefix("#")
    }

    private static func keyValue(_ line: String) -> (key: String, value: String)? {
        guard let parts = splitComment(line), let colon = parts.code.firstIndex(of: ":") else { return nil }
        let key = String(parts.code[..<colon])
        let rest = parts.code[parts.code.index(after: colon)...]
        guard !key.isEmpty, key.allSatisfy({ $0.isLetter || $0 == "_" }),
              rest.isEmpty || rest.first == " " else { return nil }
        return (key, rest.trimmingCharacters(in: .whitespaces))
    }

    /// Split a YAML comment outside quoted scalars. Unsupported escapes and
    /// unterminated quotes are left to the raw editor.
    private static func splitComment(_ line: String) -> (code: String, comment: String?)? {
        let chars = Array(line)
        var quote: Character?
        var index = 0
        while index < chars.count {
            let char = chars[index]
            if let active = quote {
                if active == "\"" && char == "\\" { index += 2; continue }
                if active == "'" && char == "'" && index + 1 < chars.count && chars[index + 1] == "'" {
                    index += 2
                    continue
                }
                if char == active { quote = nil }
            } else if char == "\"" || char == "'" {
                quote = char
            } else if char == "#" && (index == 0 || chars[index - 1].isWhitespace) {
                let before = String(chars[..<index])
                let code = String(before.reversed().drop(while: { $0 == " " }).reversed())
                return (code, String(chars[index...]))
            }
            index += 1
        }
        guard quote == nil else { return nil }
        return (line, nil)
    }

    private static func scalar(_ text: String) -> String? {
        let value = text.trimmingCharacters(in: .whitespaces)
        guard let first = value.first else { return nil }
        if first == "\"" {
            return try? JSONDecoder().decode(String.self, from: Data(value.utf8))
        }
        if first == "'" {
            guard value.count >= 2, value.last == "'" else { return nil }
            let inner = String(value.dropFirst().dropLast())
            var result = ""
            let chars = Array(inner)
            var index = 0
            while index < chars.count {
                if chars[index] == "'" {
                    guard index + 1 < chars.count, chars[index + 1] == "'" else { return nil }
                    result.append("'")
                    index += 2
                } else {
                    result.append(chars[index])
                    index += 1
                }
            }
            return result
        }
        let forbiddenFirst = "!&*[]{}#,|>@`%\"'"
        guard !forbiddenFirst.contains(first), value != "~", value.lowercased() != "null",
              !value.hasPrefix("- "), !value.hasPrefix("? "), !value.hasPrefix(": "),
              !value.contains(where: { "[]{}:,#\"'\t\n\r".contains($0) }) else { return nil }
        return value
    }

    private static func parseList(_ text: String) -> [String]? {
        let value = text.trimmingCharacters(in: .whitespaces)
        guard value.first == "[", value.last == "]" else { return nil }
        let chars = Array(value.dropFirst().dropLast())
        if chars.allSatisfy(\.isWhitespace) { return [] }
        var tokens: [String] = []
        var start = 0
        var quote: Character?
        var index = 0
        while index < chars.count {
            let char = chars[index]
            if let active = quote {
                if active == "\"" && char == "\\" { index += 2; continue }
                if active == "'" && char == "'" && index + 1 < chars.count && chars[index + 1] == "'" {
                    index += 2
                    continue
                }
                if char == active { quote = nil }
            } else if char == "\"" || char == "'" {
                quote = char
            } else if char == "," {
                guard let token = scalar(String(chars[start..<index])) else { return nil }
                tokens.append(token)
                start = index + 1
            }
            index += 1
        }
        guard quote == nil, let token = scalar(String(chars[start...])) else { return nil }
        tokens.append(token)
        return tokens
    }

    private static func quote(_ value: String) -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.withoutEscapingSlashes]
        guard let data = try? encoder.encode(value), let result = String(data: data, encoding: .utf8) else { return "\"\"" }
        return result
    }

    private static func list(_ values: [String]) -> String { "[" + values.map(quote).joined(separator: ", ") + "]" }

    private static func commentSuffix(_ comment: String?) -> String {
        comment.map { " " + $0 } ?? ""
    }

    private static func replacingValue(in line: String, with value: String?) -> String? {
        guard let parts = splitComment(line), let colon = parts.code.firstIndex(of: ":") else { return nil }
        return String(parts.code[...colon]) + (value.map { " " + $0 } ?? "") + commentSuffix(parts.comment)
    }

    /// Retain comments when a block list is edited or a rule is removed.
    private static func comments(in lines: [String], indent: String) -> [String] {
        lines.compactMap { line in
            if trivia(line) { return line }
            guard let parts = splitComment(line), let comment = parts.comment else { return nil }
            return indent + comment
        }
    }
}
