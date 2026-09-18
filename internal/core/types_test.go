package core

import (
	"errors"
	"os"
	"path/filepath"
	"testing"
)

func TestSortResultPrintSummary(t *testing.T) {
	// Case 1: Moved > 0 with various error categories
	res := &SortResult{
		Moved:   3,
		Deleted: 1,
		Skipped: 2,
		Errors: []error{
			os.ErrNotExist,
			os.ErrPermission,
			errors.New("custom: permission denied"),
			errors.New("custom: file exists"),
			errors.New("custom: no such file"),
			errors.New("custom: directory not empty"),
			errors.New("custom: invalid argument"),
			errors.New("unexpected failure"),
		},
	}
	res.PrintSummary()

	// Case 2: Deduped > 0
	resDeduped := &SortResult{
		Deduped: 5,
	}
	resDeduped.PrintSummary()

	// Case 3: Renamed > 0
	resRenamed := &SortResult{
		Renamed: 2,
	}
	resRenamed.PrintSummary()

	// Case 4: Zero values
	resEmpty := &SortResult{}
	resEmpty.PrintSummary()
}

func TestOSFileSystem(t *testing.T) {
	fs := OSFileSystem{}
	dir := t.TempDir()

	subDir := filepath.Join(dir, "subdir")
	if err := fs.MkdirAll(subDir, 0755); err != nil {
		t.Fatalf("MkdirAll failed: %v", err)
	}

	filePath := filepath.Join(subDir, "test.txt")
	if err := os.WriteFile(filePath, []byte("hello"), 0644); err != nil {
		t.Fatalf("WriteFile failed: %v", err)
	}

	info, err := fs.Stat(filePath)
	if err != nil {
		t.Fatalf("Stat failed: %v", err)
	}
	if info.Size() != 5 {
		t.Errorf("Stat size = %d, want 5", info.Size())
	}

	entries, err := fs.ReadDir(subDir)
	if err != nil {
		t.Fatalf("ReadDir failed: %v", err)
	}
	if len(entries) != 1 || entries[0].Name() != "test.txt" {
		t.Errorf("ReadDir entries = %v, want [test.txt]", entries)
	}

	renamedPath := filepath.Join(subDir, "renamed.txt")
	if err := fs.Rename(filePath, renamedPath); err != nil {
		t.Fatalf("Rename failed: %v", err)
	}

	if !fs.IsNotExist(os.ErrNotExist) {
		t.Errorf("IsNotExist failed for os.ErrNotExist")
	}

	if err := fs.Remove(renamedPath); err != nil {
		t.Fatalf("Remove failed: %v", err)
	}

	if err := fs.RemoveAll(subDir); err != nil {
		t.Fatalf("RemoveAll failed: %v", err)
	}
}
