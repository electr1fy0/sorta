package ops

import (
	"errors"
	"os"
	"path/filepath"
	"testing"

	"github.com/electr1fy0/sorta/internal/core"
)

func TestExecutor_Execute(t *testing.T) {
	dir := t.TempDir()

	// 1. Move operation with real OSFileSystem (FS == nil fallback)
	srcFile := filepath.Join(dir, "src.txt")
	dstFile := filepath.Join(dir, "sub", "dst.txt")
	_ = os.WriteFile(srcFile, []byte("content"), 0644)

	exec := &Executor{}
	moved, err := exec.Execute(core.FileOperation{
		OpType:   core.OpMove,
		File:     core.FileEntry{SourcePath: srcFile},
		DestPath: dstFile,
	})
	if err != nil || !moved {
		t.Fatalf("Execute move failed: moved=%v, err=%v", moved, err)
	}

	// 2. Move operation when dest == src -> no-op
	moved, err = exec.Execute(core.FileOperation{
		OpType:   core.OpMove,
		File:     core.FileEntry{SourcePath: dstFile},
		DestPath: dstFile,
	})
	if err != nil || moved {
		t.Errorf("expected no-op for same src/dst: moved=%v, err=%v", moved, err)
	}

	// 3. Delete operation
	deleted, err := exec.Execute(core.FileOperation{
		OpType: core.OpDelete,
		File:   core.FileEntry{SourcePath: dstFile},
	})
	if err != nil || !deleted {
		t.Fatalf("Execute delete failed: deleted=%v, err=%v", deleted, err)
	}

	// 4. Default / OpSkip operation
	skipped, err := exec.Execute(core.FileOperation{
		OpType: core.OpSkip,
	})
	if err != nil || skipped {
		t.Errorf("expected false for OpSkip: skipped=%v, err=%v", skipped, err)
	}
}

func TestExecutor_ExecuteErrors(t *testing.T) {
	// Rename error
	mfsFailRename := &mockFSError{renameErr: errors.New("cannot rename")}
	exec := &Executor{FS: mfsFailRename}
	_, err := exec.Execute(core.FileOperation{
		OpType:   core.OpRename,
		File:     core.FileEntry{SourcePath: "a.txt"},
		DestPath: "b.txt",
	})
	if err == nil {
		t.Error("expected rename error, got nil")
	}

	// Remove error
	mfsFailRemove := &mockFSError{removeErr: errors.New("cannot remove")}
	execRemove := &Executor{FS: mfsFailRemove}
	_, err = execRemove.Execute(core.FileOperation{
		OpType: core.OpDelete,
		File:   core.FileEntry{SourcePath: "a.txt"},
	})
	if err == nil {
		t.Error("expected remove error, got nil")
	}

	// MkdirAll error
	mfsFailMkdir := &mockFSError{mkdirErr: errors.New("cannot mkdir")}
	execMkdir := &Executor{FS: mfsFailMkdir}
	_, err = execMkdir.Execute(core.FileOperation{
		OpType:   core.OpMove,
		File:     core.FileEntry{SourcePath: "a.txt"},
		DestPath: "sub/b.txt",
	})
	if err == nil {
		t.Error("expected mkdir error, got nil")
	}
}

type mockFSError struct {
	renameErr error
	removeErr error
	mkdirErr  error
	statErr   error
}

func (m *mockFSError) Rename(oldpath, newpath string) error      { return m.renameErr }
func (m *mockFSError) Remove(path string) error                  { return m.removeErr }
func (m *mockFSError) RemoveAll(path string) error               { return nil }
func (m *mockFSError) MkdirAll(path string, perm os.FileMode) error { return m.mkdirErr }
func (m *mockFSError) Stat(name string) (os.FileInfo, error)     { return nil, m.statErr }
func (m *mockFSError) ReadDir(name string) ([]os.DirEntry, error) { return nil, nil }
func (m *mockFSError) IsNotExist(err error) bool                 { return errors.Is(err, os.ErrNotExist) }
