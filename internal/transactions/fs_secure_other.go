//go:build !darwin && !linux

package transactions

import (
	"context"
	"errors"
	"io"
	"os"
	"path/filepath"

	"github.com/electr1fy0/sorta/internal/plans"
)

func secureReadFile(root, rel string) ([]byte, error) {
	if err := verifyParent(root, rel, nil); err != nil {
		return nil, err
	}
	return os.ReadFile(pathOnRoot(root, rel))
}

func createEmptyRelative(root, rel string, expected map[string]plans.Fingerprint) error {
	if err := verifyParent(root, rel, expected); err != nil {
		return err
	}
	file, err := os.OpenFile(pathOnRoot(root, rel), os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0600)
	if err != nil {
		return err
	}
	if err := file.Sync(); err != nil {
		_ = file.Close()
		return err
	}
	if err := file.Close(); err != nil {
		return err
	}
	return syncDir(filepath.Dir(pathOnRoot(root, rel)))
}

func appendRelative(root, rel string, data []byte, expected map[string]plans.Fingerprint) error {
	if err := verifyParent(root, rel, expected); err != nil {
		return err
	}
	file, err := os.OpenFile(pathOnRoot(root, rel), os.O_WRONLY|os.O_APPEND, 0)
	if err != nil {
		return err
	}
	n, writeErr := file.Write(data)
	if writeErr == nil && n != len(data) {
		writeErr = io.ErrShortWrite
	}
	if writeErr != nil {
		_ = file.Close()
		return writeErr
	}
	if err := file.Sync(); err != nil {
		_ = file.Close()
		return err
	}
	return file.Close()
}

func truncateRelative(root, rel string, size int64, expected map[string]plans.Fingerprint) error {
	if size < 0 {
		return txError("malformed_journal", "transaction event log has an invalid truncate offset")
	}
	if err := verifyParent(root, rel, expected); err != nil {
		return err
	}
	file, err := os.OpenFile(pathOnRoot(root, rel), os.O_RDWR, 0)
	if err != nil {
		return err
	}
	defer file.Close()
	info, err := file.Stat()
	if err != nil {
		return err
	}
	if !info.Mode().IsRegular() || size > info.Size() {
		return txError("malformed_journal", "transaction event log cannot be safely truncated")
	}
	if err := file.Truncate(size); err != nil {
		return err
	}
	if err := file.Sync(); err != nil {
		return err
	}
	return syncDir(filepath.Dir(pathOnRoot(root, rel)))
}

func secureReadDir(root, rel string) ([]os.DirEntry, error) {
	return os.ReadDir(pathOnRoot(root, rel))
}

func securePathExists(root, rel string, expected map[string]plans.Fingerprint) (bool, os.FileMode, error) {
	if err := verifyParent(root, rel, expected); err != nil {
		return false, 0, err
	}
	info, exists, err := inspectPath(root, rel)
	if err != nil || !exists {
		return exists, 0, err
	}
	return true, info.Mode(), nil
}

func secureSnapshot(root, rel string, hash bool, expected map[string]plans.Fingerprint) (plans.Fingerprint, os.FileMode, error) {
	return secureSnapshotContext(context.Background(), root, rel, hash, expected)
}

func secureSnapshotContext(ctx context.Context, root, rel string, hash bool, expected map[string]plans.Fingerprint) (plans.Fingerprint, os.FileMode, error) {
	if err := verifyParent(root, rel, expected); err != nil {
		return plans.Fingerprint{}, 0, err
	}
	info, exists, err := inspectPath(root, rel)
	if err != nil {
		return plans.Fingerprint{}, 0, err
	}
	if !exists {
		return plans.Fingerprint{}, 0, os.ErrNotExist
	}
	fp, err := plans.SnapshotContext(ctx, pathOnRoot(root, rel), hash)
	if err != nil {
		return plans.Fingerprint{}, 0, err
	}
	return fp, info.Mode(), nil
}

func secureRename(root, oldRel, newRel string, expected map[string]plans.Fingerprint, fileExpected plans.Fingerprint) error {
	if err := verifyParent(root, oldRel, expected); err != nil {
		return err
	}
	if err := verifyParent(root, newRel, expected); err != nil {
		return err
	}
	if err := verifyExpectedFile(root, oldRel, fileExpected); err != nil {
		return err
	}
	return renameExclusive(pathOnRoot(root, oldRel), pathOnRoot(root, newRel))
}

func secureMkdir(root, rel string, mode os.FileMode, expected map[string]plans.Fingerprint) (plans.Fingerprint, error) {
	if err := verifyParent(root, rel, expected); err != nil {
		return plans.Fingerprint{}, err
	}
	if err := os.Mkdir(pathOnRoot(root, rel), mode); err != nil {
		return plans.Fingerprint{}, err
	}
	if err := syncDir(filepath.Dir(pathOnRoot(root, rel))); err != nil {
		return plans.Fingerprint{}, err
	}
	return plans.Snapshot(pathOnRoot(root, rel), false)
}

func secureRmdir(root, rel string, expected plans.Fingerprint, parents map[string]plans.Fingerprint) error {
	if err := verifyExpectedDirectory(root, rel, expected); err != nil {
		return err
	}
	if err := os.Remove(pathOnRoot(root, rel)); err != nil {
		return err
	}
	return syncDir(filepath.Dir(pathOnRoot(root, rel)))
}

func secureRemoveFile(root, rel string, expected plans.Fingerprint, parents map[string]plans.Fingerprint) error {
	if err := verifyExpectedFile(root, rel, expected); err != nil {
		return err
	}
	if err := os.Remove(pathOnRoot(root, rel)); err != nil {
		return err
	}
	return syncDir(filepath.Dir(pathOnRoot(root, rel)))
}

func secureDirectoryEmpty(root, rel string, expected plans.Fingerprint, parents map[string]plans.Fingerprint) (bool, error) {
	if err := verifyExpectedDirectory(root, rel, expected); err != nil {
		return false, err
	}
	entries, err := os.ReadDir(pathOnRoot(root, rel))
	return len(entries) == 0, err
}

func secureSyncParent(root, rel string, expected map[string]plans.Fingerprint) error {
	if err := verifyParent(root, rel, expected); err != nil {
		return err
	}
	parent := filepath.Dir(pathOnRoot(root, rel))
	return syncDir(parent)
}

func ensureRelativeDirectory(root, rel string, mode os.FileMode, device uint64, expected map[string]plans.Fingerprint) error {
	fp, fileMode, err := secureSnapshot(root, rel, false, expected)
	if errors.Is(err, os.ErrNotExist) {
		if _, err := secureMkdir(root, rel, mode, expected); err != nil {
			return err
		}
		fp, fileMode, err = secureSnapshot(root, rel, false, expected)
	}
	if err != nil {
		return err
	}
	if !fileMode.IsDir() {
		return txError("invalid_transaction_storage", "transaction storage path is not a directory")
	}
	if device != 0 && fp.Device != device {
		return txError("cross_volume", "transaction storage path is on another volume")
	}
	return nil
}

func atomicWriteRelative(root, rel string, data []byte, expected map[string]plans.Fingerprint) error {
	if err := verifyParent(root, rel, expected); err != nil {
		return err
	}
	tmp := filepath.Join(filepath.Dir(pathOnRoot(root, rel)), ".journal-"+mustNewID()+".tmp")
	if err := os.WriteFile(tmp, data, 0600); err != nil {
		return err
	}
	if err := syncDir(filepath.Dir(tmp)); err != nil {
		_ = os.Remove(tmp)
		return err
	}
	if err := os.Rename(tmp, pathOnRoot(root, rel)); err != nil {
		_ = os.Remove(tmp)
		return err
	}
	return syncDir(filepath.Dir(pathOnRoot(root, rel)))
}

func mustNewID() string {
	id, _ := newID()
	return id
}
