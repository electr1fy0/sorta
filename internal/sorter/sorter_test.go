package sorter

import (
	"context"
	"os"
	"path/filepath"
	"testing"

	"github.com/electr1fy0/sorta/internal/config"
	"github.com/electr1fy0/sorta/internal/core"
)

func TestConfigSorterDecide(t *testing.T) {
	t.Run("moves files to matching folders", func(t *testing.T) {
		s, err := NewRuleSorter([]config.RuleSpec{
			{Folder: "Images", Keywords: []string{"jpg"}},
			{Folder: "Docs", Keywords: []string{"pdf"}},
		})
		if err != nil {
			t.Fatal(err)
		}

		files := []core.FileEntry{
			{RootDir: "/dir", SourcePath: "/dir/photo.jpg", Size: 100},
			{RootDir: "/dir", SourcePath: "/dir/doc.pdf", Size: 200},
			{RootDir: "/dir", SourcePath: "/dir/script.go", Size: 300},
		}

		ops, err := s.Decide(context.Background(), files)
		if err != nil {
			t.Fatal(err)
		}
		if len(ops) != 3 {
			t.Fatalf("expected 3 ops, got %d", len(ops))
		}

		if ops[0].OpType != core.OpMove || ops[0].DestPath != "/dir/Images/photo.jpg" {
			t.Errorf("unexpected first op: %+v", ops[0])
		}
		if ops[1].OpType != core.OpMove || ops[1].DestPath != "/dir/Docs/doc.pdf" {
			t.Errorf("unexpected second op: %+v", ops[1])
		}
		if ops[2].OpType != core.OpSkip {
			t.Errorf("expected skip for unmatched file, got %+v", ops[2])
		}
	})

	t.Run("handles empty file list", func(t *testing.T) {
		s, err := NewRuleSorter([]config.RuleSpec{
			{Folder: "Images", Keywords: []string{"jpg"}},
		})
		if err != nil {
			t.Fatal(err)
		}
		ops, err := s.Decide(context.Background(), nil)
		if err != nil {
			t.Fatal(err)
		}
		if len(ops) != 0 {
			t.Errorf("expected 0 ops, got %d", len(ops))
		}
	})

	t.Run("context cancellation", func(t *testing.T) {
		s, err := NewRuleSorter([]config.RuleSpec{
			{Folder: "Images", Keywords: []string{"jpg"}},
		})
		if err != nil {
			t.Fatal(err)
		}

		ctx, cancel := context.WithCancel(context.Background())
		cancel()

		_, err = s.Decide(ctx, []core.FileEntry{
			{RootDir: "/dir", SourcePath: "/dir/photo.jpg"},
		})
		if err == nil {
			t.Error("expected error from cancelled context")
		}
	})
}

func TestNewRuleSorterErrors(t *testing.T) {
	_, err := NewRuleSorter([]config.RuleSpec{})
	if err == nil {
		t.Error("expected error for empty rules")
	}
}

func TestGetBlacklist(t *testing.T) {
	s, err := NewRuleSorter([]config.RuleSpec{
		{Folder: "Images", Keywords: []string{"jpg"}},
	})
	if err != nil {
		t.Fatal(err)
	}
	if bl := s.GetBlacklist(); bl == nil {
		t.Error("expected non-nil blacklist")
	}
}

func TestConfigSorter(t *testing.T) {
	t.Setenv("SORTA_DIR", t.TempDir())
	dir := t.TempDir()

	// 1. NewConfigSorter with inline rules
	inlineYAML := "rules:\n  - folder: Images\n    keywords: [jpg]\n"
	cs, err := NewConfigSorter(dir, "", inlineYAML)
	if err != nil {
		t.Fatalf("NewConfigSorter inline failed: %v", err)
	}
	if cs.GetBlacklist() == nil {
		t.Error("expected non-nil blacklist")
	}

	// 2. NewConfigSorter with invalid inline
	_, err = NewConfigSorter(dir, "", "invalid: [")
	if err == nil {
		t.Error("expected error for invalid inline yaml")
	}

	// 3. NewConfigSorter from config file
	csPath, err := NewConfigSorter(dir, "", "")
	if err != nil {
		t.Fatalf("NewConfigSorter default config failed: %v", err)
	}

	files := []core.FileEntry{
		{RootDir: dir, SourcePath: filepath.Join(dir, "pic.jpg")},
	}
	ops, err := cs.Decide(context.Background(), files)
	if err != nil || len(ops) != 1 {
		t.Fatalf("cs.Decide failed: %v, ops=%v", err, ops)
	}
	_ = csPath
}

func TestDecide_CollisionsAndExistingFile(t *testing.T) {
	dir := t.TempDir()
	imagesDir := filepath.Join(dir, "Images")
	_ = os.MkdirAll(imagesDir, 0755)

	// Existing file on disk: pic_existing.jpg
	existingTarget := filepath.Join(imagesDir, "pic_existing.jpg")
	_ = os.WriteFile(existingTarget, []byte("exists"), 0644)

	s, err := NewRuleSorter([]config.RuleSpec{
		{Folder: "Images", Keywords: []string{"jpg"}},
	})
	if err != nil {
		t.Fatal(err)
	}

	files := []core.FileEntry{
		// Two files with same name in different subdirs -> collision _v1
		{RootDir: dir, SourcePath: filepath.Join(dir, "sub1", "photo.jpg")},
		{RootDir: dir, SourcePath: filepath.Join(dir, "sub2", "photo.jpg")},
		// File whose target already exists on disk -> OpSkip
		{RootDir: dir, SourcePath: filepath.Join(dir, "pic_existing.jpg")},
	}

	ops, err := s.Decide(context.Background(), files)
	if err != nil {
		t.Fatalf("Decide failed: %v", err)
	}
	if len(ops) != 3 {
		t.Fatalf("expected 3 ops, got %d", len(ops))
	}
	if filepath.Base(ops[0].DestPath) != "photo.jpg" {
		t.Errorf("expected photo.jpg, got %s", filepath.Base(ops[0].DestPath))
	}
	if filepath.Base(ops[1].DestPath) != "photo_v1.jpg" {
		t.Errorf("expected photo_v1.jpg, got %s", filepath.Base(ops[1].DestPath))
	}
	if ops[2].OpType != core.OpSkip {
		t.Errorf("expected OpSkip for existing file on disk, got %v", ops[2])
	}
}
