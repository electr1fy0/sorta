//go:build darwin

package transactions

import "golang.org/x/sys/unix"

func renameExclusive(oldPath, newPath string) error {
	return unix.RenamexNp(oldPath, newPath, unix.RENAME_EXCL)
}

func renameAtExclusive(oldDir int, oldPath string, newDir int, newPath string) error {
	return unix.RenameatxNp(oldDir, oldPath, newDir, newPath, unix.RENAME_EXCL)
}
