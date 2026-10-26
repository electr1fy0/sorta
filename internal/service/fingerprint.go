package service

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"io"
	"os"

	"github.com/electr1fy0/sorta/internal/plans"
)

// snapshotContent hashes a file in cancellable chunks and verifies that the
// path still names the same regular file after the read completes.
func snapshotContent(ctx context.Context, path string) (plans.Fingerprint, error) {
	if err := ctx.Err(); err != nil {
		return plans.Fingerprint{}, err
	}
	before, err := os.Lstat(path)
	if err != nil {
		return plans.Fingerprint{}, err
	}
	if before.Mode()&os.ModeSymlink != 0 || !before.Mode().IsRegular() {
		return plans.Fingerprint{}, &plans.Error{Code: "unsupported_file", Message: "only regular, non-symbolic files can be hashed"}
	}
	fingerprint, err := plans.Snapshot(path, false)
	if err != nil {
		return plans.Fingerprint{}, err
	}
	if fingerprint.Size != before.Size() || fingerprint.ModTime != before.ModTime().UnixNano() {
		return plans.Fingerprint{}, &plans.Error{Code: "file_changed", Message: "file changed before hashing started"}
	}
	file, err := os.Open(path)
	if err != nil {
		return plans.Fingerprint{}, err
	}
	defer file.Close()
	opened, err := file.Stat()
	if err != nil {
		return plans.Fingerprint{}, err
	}
	if !opened.Mode().IsRegular() || !os.SameFile(before, opened) || opened.Size() != before.Size() || opened.ModTime().UnixNano() != before.ModTime().UnixNano() {
		return plans.Fingerprint{}, &plans.Error{Code: "file_changed", Message: "file changed before hashing started"}
	}
	hasher := sha256.New()
	buffer := make([]byte, 128*1024)
	for {
		if err := ctx.Err(); err != nil {
			return plans.Fingerprint{}, err
		}
		n, readErr := file.Read(buffer)
		if n > 0 {
			_, _ = hasher.Write(buffer[:n])
		}
		if errors.Is(readErr, io.EOF) {
			break
		}
		if readErr != nil {
			return plans.Fingerprint{}, readErr
		}
	}
	if err := ctx.Err(); err != nil {
		return plans.Fingerprint{}, err
	}
	after, err := file.Stat()
	if err != nil {
		return plans.Fingerprint{}, err
	}
	pathAfter, err := os.Lstat(path)
	if err != nil {
		return plans.Fingerprint{}, err
	}
	if pathAfter.Mode()&os.ModeSymlink != 0 || !os.SameFile(opened, after) || !os.SameFile(after, pathAfter) || after.Size() != opened.Size() || after.ModTime().UnixNano() != opened.ModTime().UnixNano() {
		return plans.Fingerprint{}, &plans.Error{Code: "file_changed", Message: "file changed while it was being hashed"}
	}
	fingerprint.SHA256 = hex.EncodeToString(hasher.Sum(nil))
	return fingerprint, nil
}
