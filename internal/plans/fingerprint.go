package plans

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"os"
	"reflect"
)

// Snapshot returns a stable identity snapshot for a path. When hashContent is
// true, regular-file bytes are hashed and the file is re-statted after reading
// so a concurrent modification cannot silently produce a mixed fingerprint.
func Snapshot(name string, hashContent bool) (Fingerprint, error) {
	return SnapshotContext(context.Background(), name, hashContent)
}

// SnapshotContext is Snapshot with cancellation checks during content hashing.
func SnapshotContext(ctx context.Context, name string, hashContent bool) (Fingerprint, error) {
	info, err := os.Lstat(name)
	if err != nil {
		return Fingerprint{}, err
	}
	if info.Mode()&os.ModeSymlink != 0 {
		return Fingerprint{}, &Error{Code: "unsupported_symlink", Message: fmt.Sprintf("%q is a symbolic link", name)}
	}
	fp := fingerprintFromInfo(info)
	if !hashContent || !info.Mode().IsRegular() {
		return fp, nil
	}
	f, err := os.Open(name)
	if err != nil {
		return Fingerprint{}, err
	}
	defer f.Close()
	opened, err := f.Stat()
	if err != nil {
		return Fingerprint{}, err
	}
	if !opened.Mode().IsRegular() || !sameMetadata(fp, fingerprintFromInfo(opened)) {
		return Fingerprint{}, &Error{Code: "file_changed", Message: fmt.Sprintf("%q changed before it could be hashed", name)}
	}
	hashed, err := SnapshotFileContext(ctx, f, true)
	if err != nil {
		return Fingerprint{}, err
	}
	if !sameMetadata(fp, hashed) {
		return Fingerprint{}, &Error{Code: "file_changed", Message: fmt.Sprintf("%q changed while it was being hashed", name)}
	}
	return hashed, nil
}

func fingerprintFromInfo(info os.FileInfo) Fingerprint {
	device, inode := identity(info.Sys())
	return Fingerprint{Device: device, Inode: inode, Size: info.Size(), ModTime: info.ModTime().UnixNano()}
}

// FingerprintFromInfo captures identity fields from an already-open filesystem
// object. This is useful to callers that use handle-relative no-follow opens.
func FingerprintFromInfo(info os.FileInfo) Fingerprint {
	return fingerprintFromInfo(info)
}

// SnapshotFile fingerprints an already-open object without resolving its path.
// The file is read from offset zero when hashing and returned at EOF.
func SnapshotFile(file *os.File, hashContent bool) (Fingerprint, error) {
	return SnapshotFileContext(context.Background(), file, hashContent)
}

// SnapshotFileContext fingerprints an open object and checks cancellation
// between bounded reads while hashing.
func SnapshotFileContext(ctx context.Context, file *os.File, hashContent bool) (Fingerprint, error) {
	before, err := file.Stat()
	if err != nil {
		return Fingerprint{}, err
	}
	fp := fingerprintFromInfo(before)
	if !hashContent || !before.Mode().IsRegular() {
		return fp, nil
	}
	if _, err := file.Seek(0, io.SeekStart); err != nil {
		return Fingerprint{}, err
	}
	h := sha256.New()
	buf := make([]byte, 1024*1024)
	for {
		select {
		case <-ctx.Done():
			return Fingerprint{}, ctx.Err()
		default:
		}
		n, readErr := file.Read(buf)
		if n > 0 {
			if _, err := h.Write(buf[:n]); err != nil {
				return Fingerprint{}, err
			}
		}
		if errors.Is(readErr, io.EOF) {
			break
		}
		if readErr != nil {
			return Fingerprint{}, readErr
		}
	}
	after, err := file.Stat()
	if err != nil {
		return Fingerprint{}, err
	}
	if !sameMetadata(fp, fingerprintFromInfo(after)) {
		return Fingerprint{}, &Error{Code: "file_changed", Message: "file changed while it was being hashed"}
	}
	fp.SHA256 = hex.EncodeToString(h.Sum(nil))
	return fp, nil
}

func sameMetadata(a, b Fingerprint) bool {
	return a.Device == b.Device && a.Inode == b.Inode && a.Size == b.Size && a.ModTime == b.ModTime
}

// identity reads the common Dev/Ino fields exposed by Unix stat structures.
// Reflection keeps this package buildable on non-Unix platforms too; there,
// identity fields remain zero and callers still get size/time validation.
func identity(value any) (device, inode uint64) {
	if value == nil {
		return 0, 0
	}
	v := reflect.Indirect(reflect.ValueOf(value))
	if !v.IsValid() || v.Kind() != reflect.Struct {
		return 0, 0
	}
	read := func(field string) uint64 {
		f := v.FieldByName(field)
		if !f.IsValid() {
			return 0
		}
		switch f.Kind() {
		case reflect.Uint, reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64, reflect.Uintptr:
			return f.Uint()
		case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:
			if f.Int() >= 0 {
				return uint64(f.Int())
			}
		}
		return 0
	}
	return read("Dev"), read("Ino")
}

// IsCode reports whether err is a plans.Error with the requested stable code.
func IsCode(err error, code string) bool {
	var planErr *Error
	return errors.As(err, &planErr) && planErr.Code == code
}
