package cmd

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/electr1fy0/sorta/internal/plans"
	"github.com/electr1fy0/sorta/internal/service"
	"github.com/electr1fy0/sorta/internal/transactions"
)

const desktopRules = "rules:\n  - folder: Documents\n    keywords: [.txt]\n"

func resetOrganizationTest(t *testing.T) string {
	t.Helper()
	base := setupTestEnv(t)
	oldInline, oldTerminal, oldInput := inline, isTerminalFunc, cmdStdin
	inline = ""
	isTerminalFunc = func() bool { return false }
	t.Cleanup(func() { inline, isTerminalFunc, cmdStdin = oldInline, oldTerminal, oldInput })
	root := filepath.Join(base, "fixture")
	if err := os.Mkdir(root, 0755); err != nil {
		t.Fatal(err)
	}
	return root
}

func TestCLIAndDesktopShareTransactionHistoryAndUndo(t *testing.T) {
	root := resetOrganizationTest(t)
	file := filepath.Join(root, "note.txt")
	if err := os.WriteFile(file, []byte("original"), 0644); err != nil {
		t.Fatal(err)
	}
	cmdStdin = strings.NewReader("y\n")
	if err := runOrganization(service.Request{Root: root, Mode: "rules", ConfigText: desktopRules}, 1); err != nil {
		t.Fatal(err)
	}
	// A desktop Store uses a different data directory and still discovers the
	// CLI transaction because the authoritative records are root-local.
	native := transactions.New(filepath.Join(t.TempDir(), "desktop-data"))
	records, err := native.History(context.Background(), root)
	if err != nil || len(records) != 1 {
		t.Fatalf("history not shared: %+v %v", records, err)
	}
	undo, err := native.UndoPlan(context.Background(), root, records[0].ID)
	if err != nil {
		t.Fatal(err)
	}
	var ids []string
	for _, op := range undo.Operations {
		ids = append(ids, op.ID)
	}
	if _, err := native.Apply(context.Background(), undo, ids, "native-undo", nil); err != nil {
		t.Fatal(err)
	}
	data, err := os.ReadFile(file)
	if err != nil || string(data) != "original" {
		t.Fatalf("undo did not restore bytes: %q %v", data, err)
	}
}

func TestCLIUndoFindsDesktopTransaction(t *testing.T) {
	root := resetOrganizationTest(t)
	if err := os.WriteFile(filepath.Join(root, "note.txt"), []byte("original"), 0644); err != nil {
		t.Fatal(err)
	}
	native := service.New(service.Options{DataDir: t.TempDir()})
	plan, err := native.Plan(context.Background(), service.Request{Root: root, Mode: "rules", ConfigText: desktopRules}, nil)
	if err != nil {
		t.Fatal(err)
	}
	var ids []string
	for _, op := range plan.Operations {
		ids = append(ids, op.ID)
	}
	if _, err := native.Apply(context.Background(), plan.ID, ids, "native-apply", nil); err != nil {
		t.Fatal(err)
	}
	cmdStdin = strings.NewReader("y\n")
	rootCmd.SetArgs([]string{"undo", root})
	if err := rootCmd.Execute(); err != nil {
		t.Fatal(err)
	}
	if data, err := os.ReadFile(filepath.Join(root, "note.txt")); err != nil || string(data) != "original" {
		t.Fatalf("CLI failed native undo: %q %v", data, err)
	}
}

func TestOrganizationDryRunNeverCreatesConfigOrTransaction(t *testing.T) {
	root := resetOrganizationTest(t)
	if err := os.WriteFile(filepath.Join(root, "note.txt"), []byte("original"), 0644); err != nil {
		t.Fatal(err)
	}
	dryRun = true
	t.Cleanup(func() { dryRun = false })
	if err := runOrganization(service.Request{Root: root, Mode: "rules", ConfigText: desktopRules}, 1); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(root, ".sorta")); !os.IsNotExist(err) {
		t.Fatalf("dry run created transaction metadata: %v", err)
	}
	if _, err := os.Stat(filepath.Join(os.Getenv("SORTA_DIR"), "config")); !os.IsNotExist(err) {
		t.Fatalf("dry run created global config: %v", err)
	}
}

func TestOrganizationRejectsEscapingRuleBeforeMutation(t *testing.T) {
	root := resetOrganizationTest(t)
	file := filepath.Join(root, "note.txt")
	if err := os.WriteFile(file, []byte("original"), 0644); err != nil {
		t.Fatal(err)
	}
	cmdStdin = strings.NewReader("y\n")
	err := runOrganization(service.Request{Root: root, Mode: "rules", ConfigText: "rules:\n  - folder: ../escape\n    keywords: [.txt]\n"}, 1)
	if err == nil {
		t.Fatal("escaping rule accepted")
	}
	if data, err := os.ReadFile(file); err != nil || string(data) != "original" {
		t.Fatalf("source was changed: %q %v", data, err)
	}
	if _, err := os.Stat(filepath.Join(filepath.Dir(root), "escape")); !os.IsNotExist(err) {
		t.Fatalf("escaped destination created: %v", err)
	}
}

func TestSelectionDependencyClosureHandlesCyclesAndUnknownIDs(t *testing.T) {
	plan := plans.Plan{Operations: []plans.Operation{{ID: "file", DependsOn: []string{"folder"}}, {ID: "folder", DependsOn: []string{"parent"}}, {ID: "parent", DependsOn: []string{"folder"}}, {ID: "other"}}}
	ids := withDependencies(plan, []string{"file", "unknown"})
	if strings.Join(ids, ",") != "file,folder,parent" {
		t.Fatalf("unexpected closure: %v", ids)
	}
}
