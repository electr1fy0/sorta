//go:build linux

package transactions

import (
	"errors"
	"os"

	"golang.org/x/sys/unix"
)

func renameExclusive(oldPath, newPath string) error {
	err := unix.Renameat2(unix.AT_FDCWD, oldPath, unix.AT_FDCWD, newPath, unix.RENAME_NOREPLACE)
	if err == nil {
		return nil
	}
	if errors.Is(err, unix.ENOSYS) || errors.Is(err, unix.EINVAL) || errors.Is(err, unix.EOPNOTSUPP) {
		// link(2) is an atomic no-overwrite placement for the regular files the
		// transaction engine accepts. The journal can reconcile a crash between
		// linking and unlinking the old name.
		if err := os.Link(oldPath, newPath); err != nil {
			return err
		}
		if err := os.Remove(oldPath); err != nil {
			return err
		}
		return nil
	}
	return err
}

func renameAtExclusive(oldDir int, oldPath string, newDir int, newPath string) error {
	err := unix.Renameat2(oldDir, oldPath, newDir, newPath, unix.RENAME_NOREPLACE)
	if err == nil {
		return nil
	}
	if errors.Is(err, unix.ENOSYS) || errors.Is(err, unix.EINVAL) || errors.Is(err, unix.EOPNOTSUPP) {
		if err := unix.Linkat(oldDir, oldPath, newDir, newPath, 0); err != nil {
			return err
		}
		if err := unix.Unlinkat(oldDir, oldPath, 0); err != nil {
			return err
		}
		return nil
	}
	return err
}
