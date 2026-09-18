package agent

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"testing"
)

func TestSummarizeDirectory(t *testing.T) {
	dir := t.TempDir()

	// Create various files and folders
	_ = os.MkdirAll(filepath.Join(dir, "docs"), 0755)
	_ = os.MkdirAll(filepath.Join(dir, "images"), 0755)
	_ = os.WriteFile(filepath.Join(dir, "docs", "file1.pdf"), []byte("1"), 0644)
	_ = os.WriteFile(filepath.Join(dir, "images", "photo.png"), []byte("2"), 0644)
	_ = os.WriteFile(filepath.Join(dir, "README"), []byte("3"), 0644) // no extension

	snap, err := SummarizeDirectory(context.Background(), dir)
	if err != nil {
		t.Fatalf("SummarizeDirectory failed: %v", err)
	}

	if snap.FileCount != 3 {
		t.Errorf("FileCount = %d, want 3", snap.FileCount)
	}
	if snap.FolderCount != 2 {
		t.Errorf("FolderCount = %d, want 2", snap.FolderCount)
	}
	if snap.ExtensionCounts[".pdf"] != 1 || snap.ExtensionCounts[".png"] != 1 || snap.ExtensionCounts["(none)"] != 1 {
		t.Errorf("unexpected extension counts: %+v", snap.ExtensionCounts)
	}
}

func TestSummarizeDirectory_Truncation(t *testing.T) {
	dir := t.TempDir()

	// Create > 120 files
	for i := range 130 {
		name := fmt.Sprintf("file_%03d.txt", i)
		_ = os.WriteFile(filepath.Join(dir, name), []byte("content"), 0644)
	}

	snap, err := SummarizeDirectory(context.Background(), dir)
	if err != nil {
		t.Fatalf("SummarizeDirectory failed: %v", err)
	}

	if snap.FileCount != 130 {
		t.Errorf("total FileCount = %d, want 130", snap.FileCount)
	}
	if len(snap.ObservedFiles) != 120 {
		t.Errorf("ObservedFiles truncated length = %d, want 120", len(snap.ObservedFiles))
	}
}
