package ops

import (
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/electr1fy0/sorta/internal/core"
)

func TestReadLastTransactionReturnsAlreadyUndone(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)

	root := filepath.Join(home, "workspace")
	if err := os.MkdirAll(root, 0755); err != nil {
		t.Fatalf("mkdir root: %v", err)
	}

	tx := core.Transaction{
		ID:    "tx-1",
		TType: core.TAction,
		Operations: []core.FileOperation{{
			OpType:   core.OpRename,
			File:     core.FileEntry{RootDir: root, SourcePath: filepath.Join(root, "a.txt")},
			DestPath: filepath.Join(root, "b.txt"),
		}},
	}
	undo := tx
	undo.TType = core.TUndo

	writeHistory(t, tx, undo)

	_, err := readLastTransaction(root)
	if !errors.Is(err, ErrAlreadyUndone) {
		t.Fatalf("expected ErrAlreadyUndone, got %v", err)
	}
}

func TestUndoRollbackDoesNotLogUndoOnFailure(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)

	root := filepath.Join(home, "workspace")
	if err := os.MkdirAll(root, 0755); err != nil {
		t.Fatalf("mkdir root: %v", err)
	}

	tx := core.Transaction{
		ID:    "tx-1",
		TType: core.TAction,
		Operations: []core.FileOperation{{
			OpType:   core.OpRename,
			File:     core.FileEntry{RootDir: root, SourcePath: filepath.Join(root, "a.txt")},
			DestPath: filepath.Join(root, "b.txt"),
		}},
	}
	writeHistory(t, tx)

	mfs := &mockFS{
		shouldFail: map[string]error{
			"rename": errors.New("disk full"),
		},
	}

	err := undoWithFS(root, mfs)
	if err == nil || !strings.Contains(err.Error(), "failed to undo operations") {
		t.Fatalf("expected undo failure, got %v", err)
	}

	history := readHistoryLines(t)
	if len(history) != 1 {
		t.Fatalf("expected only original history entry, got %d entries", len(history))
	}
	if history[0].TType != core.TAction {
		t.Fatalf("expected original action to remain untouched, got type %v", history[0].TType)
	}

	foundRollback := false
	for _, rename := range mfs.renames {
		if strings.Contains(rename[0], "staged") && rename[1] == filepath.Join(root, "b.txt") {
			foundRollback = true
			break
		}
	}
	if !foundRollback {
		t.Fatalf("expected failed undo to roll staged file back to current location")
	}
}

func writeHistory(t *testing.T, txs ...core.Transaction) {
	t.Helper()

	sortaDir, err := core.GetSortaDir()
	if err != nil {
		t.Fatalf("get sorta dir: %v", err)
	}
	if err := os.MkdirAll(sortaDir, 0755); err != nil {
		t.Fatalf("mkdir sorta dir: %v", err)
	}

	historyPath := filepath.Join(sortaDir, "history")
	var lines []string
	for _, tx := range txs {
		data, err := json.Marshal(tx)
		if err != nil {
			t.Fatalf("marshal tx: %v", err)
		}
		lines = append(lines, string(data))
	}
	if err := os.WriteFile(historyPath, []byte(strings.Join(lines, "\n")+"\n"), 0644); err != nil {
		t.Fatalf("write history: %v", err)
	}
}

func readHistoryLines(t *testing.T) []core.Transaction {
	t.Helper()

	txs, err := GetHistory()
	if err != nil {
		t.Fatalf("get history: %v", err)
	}
	return txs
}

func TestUndo_Success_And_Errors(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("SORTA_DIR", filepath.Join(home, ".sorta"))

	root := filepath.Join(home, "workspace")
	_ = os.MkdirAll(root, 0755)

	// 1. No history error
	err := Undo(root)
	if !errors.Is(err, ErrNoHistory) {
		t.Errorf("expected ErrNoHistory, got %v", err)
	}

	// 2. Irreversible transaction
	txIrreversible := core.Transaction{
		ID:           "tx-irrev",
		TType:        core.TAction,
		Irreversible: true,
		Operations: []core.FileOperation{{
			OpType: core.OpDelete,
			File:   core.FileEntry{RootDir: root, SourcePath: filepath.Join(root, "a.txt")},
		}},
	}
	writeHistory(t, txIrreversible)
	err = Undo(root)
	if err == nil || !strings.Contains(err.Error(), "cannot undo irreversible operation") {
		t.Errorf("expected irreversible error, got %v", err)
	}

	// 3. Successful undo with relative path
	aFile := filepath.Join(root, "a.txt")
	bFile := filepath.Join(root, "b.txt")
	_ = os.WriteFile(bFile, []byte("content"), 0644)
	txValid := core.Transaction{
		ID:    "tx-valid",
		TType: core.TAction,
		Operations: []core.FileOperation{{
			OpType:   core.OpRename,
			File:     core.FileEntry{RootDir: root, SourcePath: aFile},
			DestPath: bFile,
		}},
	}
	writeHistory(t, txValid)

	// Relative path to root
	currDir, _ := os.Getwd()
	relRoot, _ := filepath.Rel(currDir, root)
	if relRoot == "" {
		relRoot = root
	}
	if err := Undo(relRoot); err != nil {
		t.Fatalf("Undo failed: %v", err)
	}
	if _, err := os.Stat(aFile); err != nil {
		t.Errorf("expected a.txt to be restored: %v", err)
	}
}

func TestGetHistory_Corrupt_And_Missing(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("SORTA_DIR", filepath.Join(home, ".sorta"))

	// 1. Missing file -> returns nil, nil
	hist, err := GetHistory()
	if err != nil || hist != nil {
		t.Errorf("expected (nil, nil) for missing history, got (%v, %v)", hist, err)
	}

	// 2. Corrupt and empty lines
	sortaDir, _ := core.GetSortaDir()
	_ = os.MkdirAll(sortaDir, 0755)
	historyPath := filepath.Join(sortaDir, "history")
	_ = os.WriteFile(historyPath, []byte("\ncorrupted json line\n{\"ID\":\"tx-1\"}\n\n"), 0644)

	txs, err := GetHistory()
	if err != nil {
		t.Fatalf("GetHistory failed: %v", err)
	}
	if len(txs) != 1 || txs[0].ID != "tx-1" {
		t.Errorf("expected 1 valid tx, got %v", txs)
	}
}

func TestLogToHistory_Error(t *testing.T) {
	t.Setenv("SORTA_DIR", "/dev/null/impossible")
	err := LogToHistory(core.Transaction{})
	if err == nil {
		t.Error("expected error writing to impossible sorta dir, got nil")
	}
}
