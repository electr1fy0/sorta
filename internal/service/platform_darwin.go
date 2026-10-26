//go:build darwin

package service

import (
	"encoding/binary"
	"os"
	"reflect"
	"strings"

	"golang.org/x/sys/unix"
)

func platformUnsupported(path string, info os.FileInfo) string {
	if info != nil {
		stat := reflect.Indirect(reflect.ValueOf(info.Sys()))
		if stat.IsValid() && stat.Kind() == reflect.Struct {
			flags := stat.FieldByName("Flags")
			if flags.IsValid() && flags.CanUint() && flags.Uint()&uint64(unix.SF_DATALESS) != 0 {
				return "cloud placeholder"
			}
		}
	}
	var finderInfo [32]byte
	if n, err := unix.Lgetxattr(path, "com.apple.FinderInfo", finderInfo[:]); err == nil && n >= 10 {
		flags := binary.BigEndian.Uint16(finderInfo[8:10])
		if flags&0x8000 != 0 || strings.EqualFold(string(finderInfo[:4]), "alis") {
			return "Finder alias"
		}
	}
	for _, name := range []string{"com.apple.icloud", "com.apple.fileutil.PlaceholderData", "com.apple.fileprovider.fpfs#P"} {
		if _, err := unix.Lgetxattr(path, name, nil); err == nil {
			return "cloud placeholder"
		}
	}
	return ""
}
