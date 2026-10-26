//go:build darwin

package transactions

import (
	"golang.org/x/sys/unix"
)

func validateRootVolume(root string) error {
	return validateDarwinRootVolumeWith(root, func(path string) (bool, string, error) {
		var stat unix.Statfs_t
		if err := unix.Statfs(path, &stat); err != nil {
			return false, "", err
		}
		return uint64(stat.Flags)&uint64(unix.MNT_LOCAL) != 0, unix.ByteSliceToString(stat.Fstypename[:]), nil
	})
}
