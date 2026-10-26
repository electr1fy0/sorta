package hash

import (
	"os"
	"reflect"
)

type FileFingerprint struct {
	Size       int64  `json:"size"`
	ModTime    int64  `json:"modTime"`
	Inode      uint64 `json:"inode"`
	Device     uint64 `json:"device"`
	ChangeTime int64  `json:"changeTime"`
}

func GetFingerprint(path string) (FileFingerprint, error) {
	return getFingerprint(path, true)
}

// GetFingerprintNoFollow captures metadata with Lstat so callers can reject a
// symbolic-link swap instead of fingerprinting its target.
func GetFingerprintNoFollow(path string) (FileFingerprint, error) {
	return getFingerprint(path, false)
}

func getFingerprint(path string, followSymlink bool) (FileFingerprint, error) {
	var info os.FileInfo
	var err error
	if followSymlink {
		info, err = os.Stat(path)
	} else {
		info, err = os.Lstat(path)
	}
	if err != nil {
		return FileFingerprint{}, err
	}
	device, changeTime := extraIdentity(info.Sys())

	return FileFingerprint{
		Size:       info.Size(),
		ModTime:    info.ModTime().UnixNano(),
		Inode:      inodeFromFileInfo(info),
		Device:     device,
		ChangeTime: changeTime,
	}, nil
}

// extraIdentity returns device and change-time metadata when exposed by the
// platform's stat structure. Device prevents inode reuse across volumes;
// change time invalidates cache entries when content changes but size and
// modification time are restored.
func extraIdentity(value any) (uint64, int64) {
	v := reflect.ValueOf(value)
	if v.Kind() == reflect.Pointer {
		v = v.Elem()
	}
	if !v.IsValid() || v.Kind() != reflect.Struct {
		return 0, 0
	}
	dev := unsignedField(v.FieldByName("Dev"))
	var times reflect.Value
	for _, field := range []string{"Ctimespec", "Ctim"} {
		times = v.FieldByName(field)
		if times.IsValid() {
			break
		}
	}
	if !times.IsValid() || times.Kind() != reflect.Struct {
		return dev, 0
	}
	sec, okSec := signedField(times.FieldByName("Sec"))
	nsec, okNSec := signedField(times.FieldByName("Nsec"))
	if !okSec || !okNSec {
		return dev, 0
	}
	return dev, sec*1e9 + nsec
}

func unsignedField(field reflect.Value) uint64 {
	if !field.IsValid() {
		return 0
	}
	switch field.Kind() {
	case reflect.Uint, reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64, reflect.Uintptr:
		return field.Uint()
	case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:
		if field.Int() >= 0 {
			return uint64(field.Int())
		}
	}
	return 0
}

func signedField(field reflect.Value) (int64, bool) {
	if !field.IsValid() {
		return 0, false
	}
	switch field.Kind() {
	case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:
		return field.Int(), true
	case reflect.Uint, reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64, reflect.Uintptr:
		return int64(field.Uint()), true
	}
	return 0, false
}
