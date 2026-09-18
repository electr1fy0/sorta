package ops

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/electr1fy0/sorta/internal/core"
)

type mockFS struct {
	renames    [][2]string
	removes    []string
	mkdirAlls  []string
	statCalls  []string
	shouldFail map[string]error
}

func (m *mockFS) Rename(oldpath, newpath string) error {
	if err, ok := m.shouldFail["rename"]; ok {
		// Only fail if we are in the commit phase (second rename)
		if strings.Contains(oldpath, "staged") && !strings.Contains(newpath, "staged") {
			delete(m.shouldFail, "rename") // Fail only once
			return err
		}
	}
	m.renames = append(m.renames, [2]string{oldpath, newpath})
	return nil
}

func (m *mockFS) Remove(path string) error {
	m.removes = append(m.removes, path)
	return nil
}

func (m *mockFS) RemoveAll(path string) error {
	return nil
}

func (m *mockFS) MkdirAll(path string, perm os.FileMode) error {
	m.mkdirAlls = append(m.mkdirAlls, path)
	return nil
}

func (m *mockFS) Stat(name string) (os.FileInfo, error) {
	m.statCalls = append(m.statCalls, name)
	return nil, nil // Return nil for simplicity in this basic mock
}

func (m *mockFS) ReadDir(name string) ([]os.DirEntry, error) {
	return nil, nil
}

func (m *mockFS) IsNotExist(err error) bool {
	return errors.Is(err, os.ErrNotExist)
}

func TestApplyOperationsSuccess(t *testing.T) {
	t.Setenv("SORTA_DIR", t.TempDir())
	mfs := &mockFS{
		shouldFail: make(map[string]error),
	}

	executor := &Executor{FS: mfs}
	reporter := &Reporter{}

	ops := []core.FileOperation{
		{
			OpType: core.OpRename,
			File: core.FileEntry{SourcePath: "file1.txt"},
			DestPath: "file1_new.txt",
		},
	}

	_, err := ApplyOperationsCtxFS(context.Background(), ".", ops, executor, reporter, mfs)
	if err != nil {
		t.Fatalf("expected success, got %v", err)
	}

	foundStaging := false
	for _, r := range mfs.renames {
		if r[0] == "file1.txt" && strings.Contains(r[1], "staged") {
			foundStaging = true
		}
	}
	if !foundStaging {
		t.Errorf("expected file1.txt to be staged")
	}

	foundCommit := false
	for _, r := range mfs.renames {
		if strings.Contains(r[0], "staged") && r[1] == "file1_new.txt" {
			foundCommit = true
		}
	}
	if !foundCommit {
		t.Errorf("expected staged file to be committed to file1_new.txt")
	}
}

func TestApplyOperationsRollback(t *testing.T) {
	t.Setenv("SORTA_DIR", t.TempDir())
	mfs := &mockFS{
		shouldFail: map[string]error{
			"rename": errors.New("disk full"),
		},
	}

	executor := &Executor{FS: mfs}
	reporter := &Reporter{}

	ops := []core.FileOperation{
		{
			OpType: core.OpRename,
			File: core.FileEntry{SourcePath: "file1.txt"},
			DestPath: "file1_new.txt",
		},
	}

	// trigger failure only during the commit phase
	_, err := ApplyOperationsCtxFS(context.Background(), ".", ops, executor, reporter, mfs)
	if err == nil {
		t.Fatal("expected failure during commit phase, got success")
	}

	// verify rollback: staged file should be moved back to source
	foundRollback := false
	for _, r := range mfs.renames {
		if strings.Contains(r[0], "staged") && r[1] == "file1.txt" {
			foundRollback = true
		}
	}
	if !foundRollback {
		t.Errorf("expected staged file to be rolled back to file1.txt")
	}
}

type dummySorter struct {
	ops []core.FileOperation
	err error
}

func (d *dummySorter) Decide(ctx context.Context, files []core.FileEntry) ([]core.FileOperation, error) {
	if d.err != nil {
		return nil, d.err
	}
	if d.ops != nil {
		return d.ops, nil
	}
	var res []core.FileOperation
	for _, f := range files {
		res = append(res, core.FileOperation{
			OpType:   core.OpMove,
			File:     f,
			DestPath: filepath.Join(f.RootDir, "Sorted", filepath.Base(f.SourcePath)),
			Size:     f.Size,
		})
	}
	return res, nil
}

func TestFilterFiles_Plan_RunSorter(t *testing.T) {
	t.Setenv("SORTA_DIR", t.TempDir())
	dir := t.TempDir()

	file1 := filepath.Join(dir, "doc1.txt")
	_ = os.WriteFile(file1, []byte("content"), 0644)

	sorter := &dummySorter{}
	exec := &Executor{}
	rep := &Reporter{}

	// 1. PlanOperations & PlanOperationsWithIgnore
	planned, err := PlanOperations(dir, sorter)
	if err != nil || len(planned) != 1 {
		t.Fatalf("PlanOperations failed: %v, len=%d", err, len(planned))
	}

	plannedIgn, err := PlanOperationsWithIgnore(dir, sorter, nil)
	if err != nil || len(plannedIgn) != 1 {
		t.Fatalf("PlanOperationsWithIgnore failed: %v", err)
	}

	// 2. FilterFiles
	res, err := FilterFiles(dir, sorter, exec, rep)
	if err != nil || res.Moved != 1 {
		t.Fatalf("FilterFiles failed: %v, res=%+v", err, res)
	}

	// 3. RunSorter: when no operations needed (no files to move)
	err = RunSorter(context.Background(), dir, &dummySorter{ops: []core.FileOperation{}}, nil)
	if err != nil {
		t.Fatalf("RunSorter empty failed: %v", err)
	}

	// 4. RunSorter: with operations
	file2 := filepath.Join(dir, "doc2.txt")
	_ = os.WriteFile(file2, []byte("content2"), 0644)
	err = RunSorter(context.Background(), dir, sorter, nil)
	if err != nil {
		t.Fatalf("RunSorter failed: %v", err)
	}
}

func TestApplyOperations_FullLifecycle_And_Nuke(t *testing.T) {
	t.Setenv("SORTA_DIR", t.TempDir())
	dir := t.TempDir()

	f1 := filepath.Join(dir, "move.txt")
	f2 := filepath.Join(dir, "dedupe.txt")
	f3 := filepath.Join(dir, "del.txt")
	f4 := filepath.Join(dir, "skip.txt")
	_ = os.WriteFile(f1, []byte("1"), 0644)
	_ = os.WriteFile(f2, []byte("2"), 0644)
	_ = os.WriteFile(f3, []byte("3"), 0644)
	_ = os.WriteFile(f4, []byte("4"), 0644)

	// Create duplicates folder for nuke testing
	duplDir := filepath.Join(dir, "duplicates")
	_ = os.MkdirAll(duplDir, 0755)
	_ = os.WriteFile(filepath.Join(duplDir, "dup.txt"), []byte("dup"), 0644)

	origNuke := DuplNuke
	DuplNuke = true
	defer func() { DuplNuke = origNuke }()

	ops := []core.FileOperation{
		{OpType: core.OpMove, File: core.FileEntry{SourcePath: f1}, DestPath: filepath.Join(dir, "Moved", "move.txt")},
		{OpType: core.OpDedupe, File: core.FileEntry{SourcePath: f2}, DestPath: filepath.Join(dir, "Deduped", "dedupe.txt")},
		{OpType: core.OpDelete, File: core.FileEntry{SourcePath: f3}},
		{OpType: core.OpSkip, File: core.FileEntry{SourcePath: f4}},
	}

	res, err := ApplyOperations(dir, ops, nil, nil)
	if err != nil {
		t.Fatalf("ApplyOperations failed: %v", err)
	}
	if res.Moved != 1 || res.Deduped != 1 || res.Deleted != 2 || res.Skipped != 1 {
		t.Errorf("unexpected SortResult counts: %+v", res)
	}

	// ApplyOperationsWithFS
	resFS, err := ApplyOperationsWithFS(dir, nil, nil, nil, core.OSFileSystem{})
	if err != nil || resFS == nil {
		t.Fatalf("ApplyOperationsWithFS failed: %v", err)
	}
}

func TestCleanEmptyFolders_DSStore(t *testing.T) {
	dir := t.TempDir()

	// Folder containing only .DS_Store
	sub := filepath.Join(dir, "only_ds")
	_ = os.MkdirAll(sub, 0755)
	_ = os.WriteFile(filepath.Join(sub, ".DS_Store"), []byte("ds"), 0644)

	err := cleanEmptyFoldersFS(dir, core.OSFileSystem{})
	if err != nil {
		t.Fatalf("cleanEmptyFoldersFS failed: %v", err)
	}

	if _, err := os.Stat(sub); !os.IsNotExist(err) {
		t.Errorf("expected only_ds folder to be cleaned up")
	}
}

func TestTopLargestFiles(t *testing.T) {
	dir := t.TempDir()

	// 1. Empty directory
	if err := TopLargestFiles(dir, 5); err != nil {
		t.Fatalf("TopLargestFiles empty failed: %v", err)
	}

	// 2. Populated files
	_ = os.WriteFile(filepath.Join(dir, "small.txt"), []byte("s"), 0644)
	_ = os.WriteFile(filepath.Join(dir, "large.txt"), []byte("large content here"), 0644)

	if err := TopLargestFiles(dir, 5); err != nil {
		t.Fatalf("TopLargestFiles populated failed: %v", err)
	}

	// 3. Error on non-existent directory
	if err := TopLargestFiles("/dev/null/impossible", 5); err == nil {
		t.Error("expected error for non-existent dir, got nil")
	}
}

func TestWalkFiles_AllFilters(t *testing.T) {
	dir := t.TempDir()

	// Normal file
	_ = os.WriteFile(filepath.Join(dir, "normal.txt"), []byte("1"), 0644)
	// Hidden file & dir
	_ = os.WriteFile(filepath.Join(dir, ".hidden.txt"), []byte("2"), 0644)
	_ = os.MkdirAll(filepath.Join(dir, ".hidden_dir"), 0755)
	_ = os.WriteFile(filepath.Join(dir, ".hidden_dir", "sub.txt"), []byte("3"), 0644)

	// Symlink
	_ = os.Symlink(filepath.Join(dir, "normal.txt"), filepath.Join(dir, "link.txt"))

	// Recurse level test
	origRecurse := RecurseLevel
	RecurseLevel = 1
	defer func() { RecurseLevel = origRecurse }()
	_ = os.MkdirAll(filepath.Join(dir, "deep", "nested", "sub"), 0755)
	_ = os.WriteFile(filepath.Join(dir, "deep", "nested", "sub", "deep.txt"), []byte("deep"), 0644)

	var files []string
	err := WalkFiles(dir, func(f core.FileEntry) error {
		files = append(files, filepath.Base(f.SourcePath))
		return nil
	})
	if err != nil {
		t.Fatalf("WalkFiles failed: %v", err)
	}

	for _, name := range files {
		if strings.HasPrefix(name, ".") || name == "link.txt" || name == "deep.txt" {
			t.Errorf("unexpected walked file: %s", name)
		}
	}
}

func TestAtomicOps_And_Rollback_EdgeCases(t *testing.T) {
	mfs := &mockFS{shouldFail: make(map[string]error)}
	exec := &Executor{FS: mfs}

	// 1. OpMove dest == src -> returns false, nil, nil
	moved, _, err := applyAtomicOperationFS(&core.FileOperation{
		OpType:   core.OpMove,
		File:     core.FileEntry{SourcePath: "a.txt"},
		DestPath: "a.txt",
	}, exec, "txn", 0, mfs)
	if err != nil || moved {
		t.Errorf("expected no-op for same src/dst: %v, %v", moved, err)
	}

	// 2. OpDelete empty source path -> error
	_, _, err = applyAtomicOperationFS(&core.FileOperation{
		OpType: core.OpDelete,
	}, exec, "txn", 0, mfs)
	if err == nil {
		t.Error("expected error for empty delete path")
	}

	// 3. OpDelete file does not exist -> returns false, nil, nil
	mfsNotExist := &mockFSError{removeErr: os.ErrNotExist}
	_, _, err = applyAtomicOperationFS(&core.FileOperation{
		OpType: core.OpDelete,
		File:   core.FileEntry{SourcePath: "missing.txt"},
	}, exec, "txn", 0, mfsNotExist)
	if err != nil {
		t.Errorf("expected nil for missing delete file, got %v", err)
	}

	// 4. OpSkip -> returns false, nil, nil
	moved, _, err = applyAtomicOperationFS(&core.FileOperation{
		OpType: core.OpSkip,
	}, exec, "txn", 0, mfs)
	if err != nil || moved {
		t.Errorf("expected no-op for OpSkip, got %v, %v", moved, err)
	}

	// 5. Unsupported op type
	_, _, err = applyAtomicOperationFS(&core.FileOperation{
		OpType: core.OperationType(99),
	}, exec, "txn", 0, mfs)
	if err == nil {
		t.Error("expected error for unsupported op type")
	}

	// 6. RollbackAllFS with empty actions and non-existent files
	actions := []rollbackAction{
		{From: "", To: ""},
		{From: "nonexistent", To: "destination"},
	}
	if err := rollbackAllFS(actions, mfs); err != nil {
		t.Errorf("expected success for empty/nonexistent rollback actions, got %v", err)
	}

	// 7. RollbackAllFS with rename failure
	mfsFailRename := &mockFSError{
		renameErr: errors.New("fail"),
	}
	actionsFail := []rollbackAction{
		{From: "fileA", To: "fileB"},
	}
	if err := rollbackAllFS(actionsFail, mfsFailRename); err == nil {
		t.Error("expected rollback error when rename fails")
	}

	// 8. WalkFilesWithIgnore
	dir := t.TempDir()
	_ = os.WriteFile(filepath.Join(dir, "f.txt"), []byte("1"), 0644)
	_ = WalkFilesWithIgnore(dir, nil, func(core.FileEntry) error { return nil })

	// 9. sortOperationsDeterministically
	sortOps := []core.FileOperation{
		{File: core.FileEntry{SourcePath: "a.txt"}, DestPath: "z.txt", OpType: core.OpMove, Size: 10},
		{File: core.FileEntry{SourcePath: "a.txt"}, DestPath: "b.txt", OpType: core.OpMove, Size: 10},
		{File: core.FileEntry{SourcePath: "a.txt"}, DestPath: "b.txt", OpType: core.OpDelete, Size: 10},
		{File: core.FileEntry{SourcePath: "a.txt"}, DestPath: "b.txt", OpType: core.OpDelete, Size: 5},
	}
	sortOperationsDeterministically(sortOps)
	if sortOps[0].DestPath != "b.txt" || sortOps[0].Size != 10 {
		t.Errorf("unexpected sort order: %+v", sortOps)
	}

	// 10. applyAtomicOperationFS edge cases
	// DestPath == SourcePath
	applied, _, err := applyAtomicOperationFS(&core.FileOperation{
		OpType:   core.OpMove,
		File:     core.FileEntry{SourcePath: "same.txt"},
		DestPath: "same.txt",
	}, exec, "txn", 0, mfs)
	if err != nil || applied {
		t.Errorf("expected false, nil for same dest and src, got %v, %v", applied, err)
	}

	// OpDelete empty src
	_, _, err = applyAtomicOperationFS(&core.FileOperation{
		OpType:   core.OpDelete,
		File:     core.FileEntry{SourcePath: ""},
	}, exec, "txn", 0, mfs)
	if err == nil {
		t.Error("expected error for delete with empty src")
	}

	// OpDelete nonexistent src
	mfsStatErr := &mockFSError{statErr: os.ErrNotExist}
	applied, _, err = applyAtomicOperationFS(&core.FileOperation{
		OpType:   core.OpDelete,
		File:     core.FileEntry{SourcePath: "nonexistent.txt"},
	}, exec, "txn", 0, mfsStatErr)
	if err != nil || applied {
		t.Errorf("expected false, nil for delete nonexistent, got %v, %v", applied, err)
	}

	// OpDelete stat error other than not exist
	mfsStatErr2 := &mockFSError{statErr: errors.New("permission denied")}
	_, _, err = applyAtomicOperationFS(&core.FileOperation{
		OpType:   core.OpDelete,
		File:     core.FileEntry{SourcePath: "file.txt"},
	}, exec, "txn", 0, mfsStatErr2)
	if err == nil {
		t.Error("expected error for delete stat error")
	}

	// RollbackAllFS mkdirAll error
	mfsMkdirErr := &mockFSError{mkdirErr: errors.New("mkdir fail")}
	actionsMkdirFail := []rollbackAction{{From: "fileA", To: "sub/fileB"}}
	if err := rollbackAllFS(actionsMkdirFail, mfsMkdirErr); err == nil {
		t.Error("expected rollback error when mkdir fails")
	}

	// RollbackAllFS stat error
	mfsStatFail := &mockFSError{statErr: errors.New("cannot stat")}
	actionsStatFail := []rollbackAction{{From: "fileA", To: "fileB"}}
	if err := rollbackAllFS(actionsStatFail, mfsStatFail); err == nil {
		t.Error("expected rollback error when stat fails")
	}

	// 11. cleanEmptyFoldersFS with .DS_Store
	dirDS := t.TempDir()
	subDS := filepath.Join(dirDS, "emptysub")
	_ = os.Mkdir(subDS, 0755)
	_ = os.WriteFile(filepath.Join(subDS, ".DS_Store"), []byte("junk"), 0644)
	if err := cleanEmptyFoldersFS(dirDS, &core.OSFileSystem{}); err != nil {
		t.Fatalf("cleanEmptyFoldersFS failed: %v", err)
	}
	if _, err := os.Stat(subDS); !os.IsNotExist(err) {
		t.Error("expected emptysub with only .DS_Store to be removed")
	}

	// 12. createTransactionDirFS error
	mfsMkdirFail := &mockFSError{mkdirErr: errors.New("cannot mkdir")}
	if _, err := createTransactionDirFS("root", mfsMkdirFail); err == nil {
		t.Error("expected error from createTransactionDirFS when MkdirAll fails")
	}
}

func TestFilterFiles(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("SORTA_DIR", t.TempDir())
	_ = os.WriteFile(filepath.Join(dir, "doc.pdf"), []byte("data"), 0644)
	sorter := &mockOpsFilterSorter{dest: filepath.Join(dir, "PDFs", "doc.pdf")}
	exec := &Executor{}
	rep := &Reporter{}
	res, err := FilterFiles(dir, sorter, exec, rep)
	if err != nil {
		t.Fatalf("FilterFiles failed: %v", err)
	}
	if res.Moved != 1 {
		t.Errorf("expected 1 moved, got %d", res.Moved)
	}

	// FilterFiles error with invalid rootDir
	_, err = FilterFiles("/dev/null/impossible", sorter, exec, rep)
	if err == nil {
		t.Error("expected error for invalid dir in FilterFiles")
	}
}

type mockOpsFilterSorter struct {
	dest string
}

func (m *mockOpsFilterSorter) Decide(ctx context.Context, files []core.FileEntry) ([]core.FileOperation, error) {
	var ops []core.FileOperation
	for _, f := range files {
		ops = append(ops, core.FileOperation{
			OpType:   core.OpMove,
			File:     f,
			DestPath: m.dest,
		})
	}
	return ops, nil
}
