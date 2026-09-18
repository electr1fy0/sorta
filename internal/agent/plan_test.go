package agent

import (
	"strings"
	"testing"
)

func TestParseExecutionPlan(t *testing.T) {
	// Valid plan
	validJSON := `{
		"summary": "Sort invoices",
		"actions": [
			{"kind": "sort_rule", "sort_rule": {"folder": "Finance", "keywords": ["invoice"]}}
		]
	}`
	plan, err := ParseExecutionPlan(validJSON)
	if err != nil {
		t.Fatalf("ParseExecutionPlan failed: %v", err)
	}
	if plan.Summary != "Sort invoices" || len(plan.Actions) != 1 {
		t.Errorf("unexpected plan: %+v", plan)
	}

	// Invalid JSON
	_, err = ParseExecutionPlan("invalid json")
	if err == nil {
		t.Error("expected error for invalid JSON, got nil")
	}

	// Validation error: both request_filenames and actions
	conflictJSON := `{
		"summary": "Clarify and sort",
		"request_filenames": ["need filenames"],
		"actions": [{"kind": "dedupe"}]
	}`
	_, err = ParseExecutionPlan(conflictJSON)
	if err == nil {
		t.Error("expected error for conflicting request_filenames and actions, got nil")
	}
}

func TestPlannedAction_NormalizeErrors(t *testing.T) {
	// 1. sort_rule nil
	a1 := PlannedAction{Kind: ActionSortRule}
	if err := a1.normalize(); err == nil {
		t.Error("expected error for nil sort_rule")
	}

	// 2. sort_rule empty folder
	a2 := PlannedAction{Kind: ActionSortRule, SortRule: &SortRuleAction{Folder: ""}}
	if err := a2.normalize(); err == nil {
		t.Error("expected error for empty sort_rule folder")
	}

	// 3. sort_rule empty keywords
	a3 := PlannedAction{Kind: ActionSortRule, SortRule: &SortRuleAction{Folder: "Docs", Keywords: []string{" "}}}
	if err := a3.normalize(); err == nil {
		t.Error("expected error for empty sort_rule keywords")
	}

	// 4. rename nil
	a4 := PlannedAction{Kind: ActionRename}
	if err := a4.normalize(); err == nil {
		t.Error("expected error for nil rename")
	}

	// 5. rename invalid target (escaping ..)
	a5 := PlannedAction{Kind: ActionRename, Rename: &RenameAction{Files: []string{"../outside.txt"}}}
	if err := a5.normalize(); err == nil {
		t.Error("expected error for escaping rename target")
	}

	// 6. mkdir nil
	a6 := PlannedAction{Kind: ActionMkdir}
	if err := a6.normalize(); err == nil {
		t.Error("expected error for nil mkdir")
	}

	// 7. mkdir invalid path
	a7 := PlannedAction{Kind: ActionMkdir, Mkdir: &MkdirAction{Path: "/absolute/path"}}
	if err := a7.normalize(); err == nil {
		t.Error("expected error for absolute mkdir path")
	}

	// 8. unsupported kind
	a8 := PlannedAction{Kind: ActionKind("unknown")}
	if err := a8.normalize(); err == nil {
		t.Error("expected error for unsupported kind")
	}

	// Valid normalizations
	vDedupe := PlannedAction{Kind: ActionDedupe}
	if err := vDedupe.normalize(); err != nil {
		t.Errorf("normalize dedupe failed: %v", err)
	}

	vSort := PlannedAction{Kind: ActionSortRule, SortRule: &SortRuleAction{Folder: " Docs ", Keywords: []string{" k1 ", " "}}}
	if err := vSort.normalize(); err != nil || vSort.SortRule.Folder != "Docs" || len(vSort.SortRule.Keywords) != 1 {
		t.Errorf("normalize sort failed: %v", err)
	}

	vRename := PlannedAction{Kind: ActionRename, Rename: &RenameAction{Files: []string{" a/b.txt "}}}
	if err := vRename.normalize(); err != nil || vRename.Rename.Files[0] != "a/b.txt" {
		t.Errorf("normalize rename failed: %v", err)
	}

	vMkdir := PlannedAction{Kind: ActionMkdir, Mkdir: &MkdirAction{Path: " new_dir "}}
	if err := vMkdir.normalize(); err != nil || vMkdir.Mkdir.Path != "new_dir" {
		t.Errorf("normalize mkdir failed: %v", err)
	}

	// Validate cleans request_filenames
	pClean := ExecutionPlan{RequestFilenames: []string{" q1 ", " "}}
	if err := pClean.Validate(); err != nil || len(pClean.RequestFilenames) != 1 || pClean.RequestFilenames[0] != "q1" {
		t.Errorf("Validate cleanup failed: %v", err)
	}
}

func TestPlannedAction_ToSorter(t *testing.T) {
	// Dedupe
	a1 := PlannedAction{Kind: ActionDedupe}
	s1, err := a1.ToSorter()
	if err != nil || s1 == nil {
		t.Fatalf("ToSorter dedupe failed: %v", err)
	}

	// Rename
	t.Setenv("GROQ_API_KEY", "dummy-key")
	a2 := PlannedAction{Kind: ActionRename, Rename: &RenameAction{Files: []string{"a.txt"}}}
	s2, err := a2.ToSorter()
	if err != nil || s2 == nil {
		t.Fatalf("ToSorter rename failed: %v", err)
	}

	// SortRule
	a3 := PlannedAction{Kind: ActionSortRule, SortRule: &SortRuleAction{Folder: "Docs", Keywords: []string{"doc"}}}
	s3, err := a3.ToSorter()
	if err != nil || s3 == nil {
		t.Fatalf("ToSorter sort_rule failed: %v", err)
	}

	// Invalid
	a4 := PlannedAction{Kind: ActionKind("other")}
	_, err = a4.ToSorter()
	if err == nil {
		t.Error("expected error for unknown kind, got nil")
	}
}

func TestExecutionPlan_String(t *testing.T) {
	// Empty actions
	pEmpty := ExecutionPlan{Summary: "Do nothing"}
	if s := pEmpty.String(); !strings.Contains(s, "No actions planned.") {
		t.Errorf("expected 'No actions planned.', got %q", s)
	}

	// Populated actions with all kinds
	pAll := ExecutionPlan{
		Summary: "Comprehensive plan",
		Actions: []PlannedAction{
			{Kind: ActionSortRule, SortRule: &SortRuleAction{Folder: "Docs", Keywords: []string{"pdf"}}},
			{Kind: ActionDedupe},
			{Kind: ActionRename, Rename: &RenameAction{Files: nil}},
			{Kind: ActionRename, Rename: &RenameAction{Files: []string{"file1.txt", "file2.txt"}}},
			{Kind: ActionMkdir, Mkdir: &MkdirAction{Path: "output"}},
			{Kind: ActionKind("custom")},
		},
	}
	s := pAll.String()
	for _, expected := range []string{
		"Goal summary: Comprehensive plan",
		"1. sort into \"Docs\" using [pdf]",
		"2. remove duplicates",
		"3. rename files across the directory",
		"4. rename selected files: file1.txt, file2.txt",
		"5. create directory \"output\"",
		"6. custom",
	} {
		if !strings.Contains(s, expected) {
			t.Errorf("plan string missing %q in:\n%s", expected, s)
		}
	}
}

func TestNormalizeRelativePath(t *testing.T) {
	tests := []struct {
		input string
		want  string
		err   bool
	}{
		{"docs/file.txt", "docs/file.txt", false},
		{"file.txt", "file.txt", false},
		{"", "", true},
		{".", "", true},
		{"   ", "", true},
		{"/abs/path", "", true},
		{"..", "", true},
		{"../outside", "", true},
	}

	for _, tc := range tests {
		got, err := normalizeRelativePath(tc.input)
		if (err != nil) != tc.err {
			t.Errorf("normalizeRelativePath(%q) err = %v, wantErr %v", tc.input, err, tc.err)
		}
		if got != tc.want {
			t.Errorf("normalizeRelativePath(%q) = %q, want %q", tc.input, got, tc.want)
		}
	}
}
