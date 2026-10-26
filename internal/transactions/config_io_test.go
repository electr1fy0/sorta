package transactions

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"testing"

	"github.com/electr1fy0/sorta/internal/plans"
)

func TestReadRelativeFileAndMissingPath(t *testing.T) {
	root := t.TempDir()
	if err := os.Mkdir(filepath.Join(root, ".sorta"), 0755); err != nil {
		t.Fatal(err)
	}
	name := filepath.Join(root, ".sorta", "config")
	if err := os.WriteFile(name, []byte("config-v1"), 0600); err != nil {
		t.Fatal(err)
	}
	data, mode, err := ReadRelativeFile(context.Background(), root, ".sorta/config", 32)
	if err != nil {
		t.Fatal(err)
	}
	if string(data) != "config-v1" || mode.Perm() != 0600 {
		t.Fatalf("read = %q, mode %04o; want config-v1, 0600", data, mode.Perm())
	}
	for _, rel := range []string{"missing", "not-created/config"} {
		if _, _, err := ReadRelativeFile(context.Background(), root, rel, 32); !errors.Is(err, os.ErrNotExist) {
			t.Errorf("read %q error = %v, want os.ErrNotExist", rel, err)
		}
	}
	if _, err := os.Lstat(filepath.Join(root, "not-created")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("read-only lookup created the missing parent directory: %v", err)
	}
}

func TestWriteRelativeFileCreatesConfigAndChecksRevision(t *testing.T) {
	root := t.TempDir()
	checks := 0
	if err := WriteRelativeFile(context.Background(), root, ".sorta/config", []byte("first"), 0600, func(current []byte, exists bool) error {
		checks++
		if exists || len(current) != 0 {
			return errors.New("new config unexpectedly exists")
		}
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	if checks != 2 {
		t.Fatalf("check called %d times, want 2", checks)
	}
	got, mode, err := ReadRelativeFile(context.Background(), root, ".sorta/config", 32)
	if err != nil {
		t.Fatal(err)
	}
	if string(got) != "first" || mode.Perm() != 0600 {
		t.Fatalf("saved = %q, mode %04o; want first, 0600", got, mode.Perm())
	}

	checks = 0
	revisionConflict := &plans.Error{Code: "config_revision_conflict", Message: "reload config"}
	err = WriteRelativeFile(context.Background(), root, ".sorta/config", []byte("our-update"), 0600, func(current []byte, exists bool) error {
		checks++
		if !exists {
			return errors.New("config unexpectedly absent")
		}
		if checks == 1 {
			if string(current) != "first" {
				return errors.New("first callback did not observe original content")
			}
			return os.WriteFile(filepath.Join(root, ".sorta", "config"), []byte("external-update"), 0600)
		}
		if string(current) != "external-update" {
			return errors.New("second callback did not observe external content")
		}
		return revisionConflict
	})
	if !errors.Is(err, revisionConflict) {
		t.Fatalf("write error = %v, want revision callback error", err)
	}
	if got := readFixture(t, root, ".sorta/config"); got != "external-update" {
		t.Fatalf("external revision overwritten: %q", got)
	}
}

func TestWriteRelativeFileRejectsReservedAndEscapingPaths(t *testing.T) {
	base := t.TempDir()
	root := filepath.Join(base, "root")
	if err := os.Mkdir(root, 0755); err != nil {
		t.Fatal(err)
	}
	for _, rel := range []string{
		"../outside",
		".sorta/transactions/id/journal.json",
		".sorta/legacy-transactions/id/staged",
		".SORTA/Transactions/id/journal.json",
		".sorta/holding/plan/file",
		".SoRtA/Holding/plan/file",
	} {
		err := WriteRelativeFile(context.Background(), root, rel, []byte("bad"), 0600, nil)
		if err == nil {
			t.Errorf("write to %q unexpectedly succeeded", rel)
		}
	}
	if _, err := os.Stat(filepath.Join(base, "outside")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("outside path unexpectedly exists or stat failed unexpectedly: %v", err)
	}
}

func TestReadRelativeFileBounded(t *testing.T) {
	root := t.TempDir()
	if err := os.WriteFile(filepath.Join(root, "large"), []byte("12345"), 0600); err != nil {
		t.Fatal(err)
	}
	_, _, err := ReadRelativeFile(context.Background(), root, "large", 4)
	requireCode(t, err, "config_too_large")
}

func TestWriteRelativeFileRejectsLeafSymlinkSwap(t *testing.T) {
	root := t.TempDir()
	outside := filepath.Join(t.TempDir(), "outside-config")
	if err := os.WriteFile(outside, []byte("private"), 0600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(root, "config"), []byte("old"), 0600); err != nil {
		t.Fatal(err)
	}
	swapped := false
	err := WriteRelativeFile(context.Background(), root, "config", []byte("new"), 0600, func([]byte, bool) error {
		if !swapped {
			swapped = true
			if err := os.Remove(filepath.Join(root, "config")); err != nil {
				return err
			}
			if err := os.Symlink(outside, filepath.Join(root, "config")); err != nil {
				return err
			}
		}
		return nil
	})
	requireCode(t, err, "config_path_invalid")
	if got := readFixture(t, filepath.Dir(outside), filepath.Base(outside)); got != "private" {
		t.Fatalf("symlink target changed to %q", got)
	}
}

func TestWriteRelativeFileRejectsParentSymlinkSwap(t *testing.T) {
	root := t.TempDir()
	parent := filepath.Join(root, "settings")
	if err := os.Mkdir(parent, 0755); err != nil {
		t.Fatal(err)
	}
	external := t.TempDir()
	moved := filepath.Join(root, "settings-moved")
	swapped := false
	err := WriteRelativeFile(context.Background(), root, "settings/config", []byte("new"), 0600, func([]byte, bool) error {
		if !swapped {
			swapped = true
			if err := os.Rename(parent, moved); err != nil {
				return err
			}
			if err := os.Symlink(external, parent); err != nil {
				return err
			}
		}
		return nil
	})
	requireCode(t, err, "parent_changed")
	if _, err := os.Lstat(filepath.Join(external, "config")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("config escaped through swapped parent: %v", err)
	}
}
