package service

import (
	"context"
	"os"
	"path/filepath"
	"testing"

	"github.com/electr1fy0/sorta/internal/plans"
)

func TestAutoSortOnlyObservedFilesAndRespectUndo(t *testing.T) {
	ctx := context.Background()
	s := testService(t, Options{})
	root := makeRoot(t)
	writeFile(t, root, ".sorta/config", catchAllConfig+"ignore:\n  - '*.skip'\n")
	snapshot := func(name string) plans.Fingerprint {
		fp, err := plans.Snapshot(filepath.Join(root, name), false)
		if err != nil {
			t.Fatal(err)
		}
		return fp
	}
	dir := snapshot("")
	a := Arrivals{Root: root, Device: dir.Device, Inode: dir.Inode, Files: map[string]plans.Fingerprint{}}
	for _, name := range []string{"new.txt", "old.txt", "changing.txt", "wait.crdownload", "x.skip", ".secret", "sub/doc.txt"} {
		writeFile(t, root, name, "before")
		if name != "old.txt" && name != "sub/doc.txt" {
			a.Files[name] = snapshot(name)
		}
	}
	writeFile(t, root, "changing.txt", "after with changes")
	if err := os.Symlink(filepath.Join(root, "old.txt"), filepath.Join(root, "link")); err != nil {
		t.Fatal(err)
	}
	a.Files["link"] = snapshot("old.txt")
	for _, name := range []string{"sub/doc.txt", "../out", "/absolute"} {
		a.Files[name] = snapshot("new.txt")
		if _, err := s.AutoSort(ctx, a); !plans.IsCode(err, "invalid_request") {
			t.Fatalf("accepted %q: %v", name, err)
		}
		delete(a.Files, name)
	}
	a.Inode++
	if _, err := s.AutoSort(ctx, a); !plans.IsCode(err, "folder_changed") {
		t.Fatalf("root replacement: %v", err)
	}
	a.Inode--
	if moved, err := s.AutoSort(ctx, a); err != nil || moved != 1 {
		t.Fatalf("moved %d: %v", moved, err)
	}
	for _, name := range []string{"Sorted/new.txt", "old.txt", "changing.txt", "wait.crdownload", "x.skip", ".secret", "sub/doc.txt", "link"} {
		if _, err := os.Lstat(filepath.Join(root, name)); err != nil {
			t.Fatal(err)
		}
	}
	records, err := s.History(ctx, root)
	if err != nil || len(records) != 1 {
		t.Fatalf("history: %v %v", records, err)
	}
	undo, err := s.PlanUndo(ctx, root, records[0].ID)
	if err != nil {
		t.Fatal(err)
	}
	if _, err = s.Apply(ctx, undo.ID, allIDs(undo), "undo-watch", nil); err != nil {
		t.Fatal(err)
	}
	a.Files["new.txt"] = snapshot("new.txt")
	if moved, err := s.AutoSort(ctx, a); err != nil || moved != 0 {
		t.Fatalf("sorted undo: %d %v", moved, err)
	}
}
