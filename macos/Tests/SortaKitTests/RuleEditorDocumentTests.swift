import Foundation
import Testing
@testable import SortaKit

struct RuleEditorDocumentTests {

    @Test func defaultConfigurationSupportsVisualEdits() throws {
        let text = """
        rules:
          - folder: Finance
            keywords: [invoice, bill, .pdf]

          - folder: Music
            keywords: [track, song, .mp3]

          - folder: Others
            catch_all: true

        ignore:
          - "*.tmp"
        """
        var document = try #require(RuleEditorDocument(text: text))
        #expect(document.rules.map(\.folder) == ["Finance", "Music", "Others"])
        #expect(document.ignoredPatterns == ["*.tmp"])
        var rule = document.rules[0]
        rule.folder = "Finance/2026"
        let updateRuleResult1 = document.updateRule(at: 0, with: rule)
        #expect(updateRuleResult1)
        #expect(document.text.contains("keywords: [invoice, bill, .pdf]"))
        #expect(document.text.contains("folder: \"Finance/2026\""))
        let moveRuleResult2 = document.moveRule(from: 0, to: 1)
        #expect(moveRuleResult2)
        #expect(document.rules.map(\.folder) == ["Music", "Finance/2026", "Others"])
        let appendIgnoreResult3 = document.appendIgnore("!important.tmp")
        #expect(appendIgnoreResult3)
        let moveIgnoreResult4 = document.moveIgnore(from: 1, to: 0)
        #expect(moveIgnoreResult4)
        #expect(document.ignoredPatterns == ["!important.tmp", "*.tmp"])
    }

    @Test func editsPreserveCommentsAndUnchangedSource() throws {
        let text = """
        # Configuration for this folder
        rules: # destinations
          # Documents first
          - folder: Documents # destination
            keywords:
              - ".pdf" # extension
              # Keep this note
              - 'tax, 2026' # label
            priority: 10

          # Code rule
          - folder: Code
            regex: ["\\\\.go$"] # expression

        # Skip generated files
        ignore:
          - "*.tmp" # temporary
          - "!keep.tmp"
        """
        var document = try #require(RuleEditorDocument(text: text))
        #expect(document.rules[0].keywords == [".pdf", "tax, 2026"])
        #expect(document.rules[1].regularExpressions == [#"\.go$"#])
        var rule = document.rules[0]
        rule.folder = "Documents/Taxes"
        rule.keywords = [".docx", "invoice #1"]
        rule.matchAll = true
        let updateRuleResult5 = document.updateRule(at: 0, with: rule)
        #expect(updateRuleResult5)
        #expect(document.text.contains("keywords: [\".docx\", \"invoice #1\"]"))
        #expect(document.text.contains("  - folder: \"Documents/Taxes\" # destination"))
        for comment in ["# Configuration for this folder", "# destinations", "# Documents first",
                        "# destination", "# extension", "# Keep this note", "# label",
                        "# Code rule", "# expression", "# Skip generated files", "# temporary"] {
            #expect(document.text.contains(comment))
        }
        #expect(document.text.contains("regex: [\"\\\\.go$\"] # expression"))
        #expect(document.rules[0].matchAll)
        let updateIgnoreResult6 = document.updateIgnore(at: 0, with: "*.cache")
        #expect(updateIgnoreResult6)
        #expect(document.text.contains("# temporary"))
    }

    @Test func removeRulesAndPatternsWithoutLosingComments() throws {
        var document = try #require(RuleEditorDocument(text: """
        rules: # header
          # rule note
          - folder: Docs # destination
            keywords: [.pdf] # match
        ignore:
          - "*.tmp" # ignored
        """))
        let removeRuleResult7 = document.removeRule(at: 0)
        #expect(removeRuleResult7)
        #expect(document.rules.isEmpty)
        #expect(document.text.contains("rules: [] # header"))
        #expect(document.text.contains("# rule note"))
        #expect(document.text.contains("# destination"))
        #expect(document.text.contains("# match"))
        let removeIgnoreResult8 = document.removeIgnore(at: 0)
        #expect(removeIgnoreResult8)
        #expect(document.ignoredPatterns.isEmpty)
        #expect(document.text.contains("# ignored"))
        let appendRuleResult9 = document.appendRule(EditableSortRule(folder: "Images", keywords: [".png"]))
        #expect(appendRuleResult9)
        let appendIgnoreResult10 = document.appendIgnore("*.cache")
        #expect(appendIgnoreResult10)
        #expect(document.rules.map(\.folder) == ["Images"])
        #expect(document.ignoredPatterns == ["*.cache"])
    }

    @Test func quotedValuesAndInlineIgnoreRoundTrip() throws {
        var document = try #require(RuleEditorDocument(text: """
        ignore: ['*.tmp', "!keep #1"] # note
        rules:
          - keywords: ["one, two", 'Bob''s files', "!draft"]
            folder: "A # B"
            match: all
            priority: 4
        """))
        #expect(document.rules[0].folder == "A # B")
        #expect(document.rules[0].keywords == ["one, two", "Bob's files", "!draft"])
        #expect(document.rules[0].matchAll)
        #expect(document.rules[0].priority == 4)
        let updateIgnoreResult11 = document.updateIgnore(at: 1, with: #"file"name"#)
        #expect(updateIgnoreResult11)
        #expect(document.ignoredPatterns == ["*.tmp", #"file"name"#])
        #expect(document.text.contains("# note"))
        var rule = document.rules[0]
        rule.folder = #"A "quoted" folder"#
        rule.regularExpressions = [#"^a\d+$"#]
        rule.priority = 9
        let updateRuleResult12 = document.updateRule(at: 0, with: rule)
        #expect(updateRuleResult12)
        #expect(document.rules[0] == rule)
    }

    @Test func crlfAndFinalNewlineArePreserved() throws {
        var document = try #require(RuleEditorDocument(text: "rules:\r\n  - folder: Docs\r\n    keywords: [.pdf]\r\n"))
        let appendIgnoreResult13 = document.appendIgnore("*.tmp")
        #expect(appendIgnoreResult13)
        #expect(document.text.hasSuffix("\r\n"))
        #expect(!document.text.replacingOccurrences(of: "\r\n", with: "").contains("\n"))
        #expect(document.ignoredPatterns == ["*.tmp"])
    }

    @Test func unsupportedYAMLRemainsAvailableForRawEditing() {
        let unsupported = [
            "rules:\n  - folder: &destination Docs\n    keywords: [.pdf]\n",
            "rules:\n  - folder: Docs\n    keywords: [*alias]\n",
            "rules:\n  - folder: >\n      Documents\n    keywords: [.pdf]\n",
            "rules:\n  - folder: Docs\n    keywords: [.pdf]\n    future_field: value\n",
            "rules: [{folder: Docs, keywords: [.pdf]}]\n",
            "rules:\n  - folder: Docs\n    keywords: [.pdf]\n---\n",
            "Documents = .pdf\n!*.tmp\n",
            "  unexpected\nrules: []\n",
            "rules:\r\n  - folder: Docs\n    keywords: [.pdf]\n",
        ]
        for text in unsupported { #expect(RuleEditorDocument(text: text) == nil) }
    }
}
