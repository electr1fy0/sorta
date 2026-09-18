package agent

import (
	"context"
	"os"
	"path/filepath"
	"testing"
)

func TestExecutePlanCreatesFoldersAndMovesFiles(t *testing.T) {
	t.Setenv("SORTA_DIR", t.TempDir())
	dir := t.TempDir()

	filePath := filepath.Join(dir, "os_notes.pdf")
	if err := os.WriteFile(filePath, []byte("hello"), 0644); err != nil {
		t.Fatal(err)
	}

	plan := ExecutionPlan{
		Summary: "Group OS files",
		Actions: []PlannedAction{
			{Kind: ActionSortRule, SortRule: &SortRuleAction{Folder: "OS", Keywords: []string{"os"}}},
		},
	}

	if err := ExecutePlan(context.Background(), dir, plan); err != nil {
		t.Fatalf("ExecutePlan returned error: %v", err)
	}

	if _, err := os.Stat(filepath.Join(dir, "OS", "os_notes.pdf")); err != nil {
		t.Fatalf("expected sorted file to exist: %v", err)
	}

	// Test Mkdir action independently
	mkdirPlan := ExecutionPlan{
		Actions: []PlannedAction{
			{Kind: ActionMkdir, Mkdir: &MkdirAction{Path: "pyqs"}},
		},
	}
	if err := ExecutePlan(context.Background(), dir, mkdirPlan); err != nil {
		t.Fatalf("ExecutePlan mkdir failed: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, "pyqs")); err != nil {
		t.Fatalf("expected pyqs folder to exist: %v", err)
	}
}

func TestExecutePlan_DedupeAndRename(t *testing.T) {
	t.Setenv("SORTA_DIR", t.TempDir())
	t.Setenv("GROQ_API_KEY", "dummy-key")
	dir := t.TempDir()

	f1 := filepath.Join(dir, "file1.txt")
	f2 := filepath.Join(dir, "file2.txt")
	_ = os.WriteFile(f1, []byte("same content"), 0644)
	_ = os.WriteFile(f2, []byte("same content"), 0644)

	plan := ExecutionPlan{
		Summary: "Dedupe and rename",
		Actions: []PlannedAction{
			{Kind: ActionDedupe},
			{Kind: ActionRename, Rename: &RenameAction{Files: []string{"file1.txt"}}},
		},
	}

	if err := ExecutePlan(context.Background(), dir, plan); err != nil {
		t.Fatalf("ExecutePlan returned error: %v", err)
	}
}

func TestExecutePlan_Errors(t *testing.T) {
	t.Setenv("SORTA_DIR", t.TempDir())
	dir := t.TempDir()

	// 1. Mkdir error: create a file, then try to mkdir underneath it
	blockedFile := filepath.Join(dir, "blocked")
	_ = os.WriteFile(blockedFile, []byte("file"), 0644)
	planMkdirErr := ExecutionPlan{
		Actions: []PlannedAction{
			{Kind: ActionMkdir, Mkdir: &MkdirAction{Path: "blocked/sub"}},
		},
	}
	if err := ExecutePlan(context.Background(), dir, planMkdirErr); err == nil {
		t.Error("expected error for mkdir under a file, got nil")
	}

	// 2. ToSorter error (unsupported action kind)
	planUnsupported := ExecutionPlan{
		Actions: []PlannedAction{
			{Kind: ActionKind("unknown")},
		},
	}
	if err := ExecutePlan(context.Background(), dir, planUnsupported); err == nil {
		t.Error("expected error for unsupported action kind, got nil")
	}

	// 3. NewRuleSorter error (empty folder in sort rule)
	planBadRule := ExecutionPlan{
		Actions: []PlannedAction{
			{Kind: ActionSortRule, SortRule: &SortRuleAction{Folder: "", Keywords: []string{"k"}}},
		},
	}
	if err := ExecutePlan(context.Background(), dir, planBadRule); err == nil {
		t.Error("expected error for empty rule folder, got nil")
	}
}
