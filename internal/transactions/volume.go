package transactions

import (
	"strings"
)

func validateDarwinVolumeFacts(local bool, filesystem string) error {
	filesystem = strings.ToLower(strings.TrimSpace(filesystem))
	if !local || (filesystem != "apfs" && filesystem != "hfs" && filesystem != "hfs+") {
		return txError("unsupported_volume", "durable Sorta transactions require a local APFS or HFS+ filesystem")
	}
	return nil
}

func validateDarwinRootVolumeWith(root string, inspect func(string) (bool, string, error)) error {
	local, filesystem, err := inspect(root)
	if err != nil {
		return txErrorCause("volume_unavailable", "cannot determine the selected root filesystem", err)
	}
	return validateDarwinVolumeFacts(local, filesystem)
}

func validateLinuxVolumeType(filesystem uint64) error {
	switch filesystem {
	case 0x6969, 0xff534d42, 0xfe534d42: // NFS, CIFS, and SMB2
		return txError("unsupported_volume", "durable Sorta transactions do not support network filesystems")
	default:
		return nil
	}
}
