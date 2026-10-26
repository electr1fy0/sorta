//go:build !darwin && !linux

package transactions

import "os"

func renameExclusive(oldPath, newPath string) error {
	if err := os.Link(oldPath, newPath); err != nil {
		return err
	}
	return os.Remove(oldPath)
}

func renameAtExclusive(_, _ int, _, _ string) error {
	return os.ErrInvalid
}
