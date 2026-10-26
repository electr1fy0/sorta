//go:build linux

package transactions

import "golang.org/x/sys/unix"

func validateRootVolume(root string) error {
	var stat unix.Statfs_t
	if err := unix.Statfs(root, &stat); err != nil {
		return txErrorCause("volume_unavailable", "cannot determine the selected root filesystem", err)
	}
	return validateLinuxVolumeType(uint64(stat.Type))
}
