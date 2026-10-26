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

const duplicateProbeBytes = 8 * 1024

// probeDuplicateHeader reads only the first 8 KiB. The header hash is a
// rejection filter: matching headers still need a full SHA-256 comparison,
// while distinct headers can never be duplicates and avoid full-file reads.
func probeDuplicateHeader(ctx context.Context, file fileRecord) (string, error) {
	if err := ctx.Err(); err != nil {
		return "", err
	}
	before, err := os.Lstat(file.abs)
	if err != nil {
		return "", err
	}
	if before.Mode()&os.ModeSymlink != 0 || !before.Mode().IsRegular() {
		return "", &plans.Error{Code: "unsupported_file", Message: "only regular, non-symbolic files can be compared"}
	}
	if !matchesScannedFile(before, file.fp) {
		return "", changedFileError(file.rel)
	}
	opened, err := os.Open(file.abs)
	if err != nil {
		return "", err
	}
	defer opened.Close()
	openedInfo, err := opened.Stat()
	if err != nil {
		return "", err
	}
	if !openedInfo.Mode().IsRegular() || !os.SameFile(before, openedInfo) || !matchesScannedFile(openedInfo, file.fp) {
		return "", changedFileError(file.rel)
	}
	buffer := make([]byte, duplicateProbeBytes)
	n, readErr := io.ReadFull(opened, buffer)
	if readErr != nil && !errors.Is(readErr, io.EOF) && !errors.Is(readErr, io.ErrUnexpectedEOF) {
		return "", readErr
	}
	if err := ctx.Err(); err != nil {
		return "", err
	}
	after, err := opened.Stat()
	if err != nil {
		return "", err
	}
	pathAfter, err := os.Lstat(file.abs)
	if err != nil {
		return "", err
	}
	if pathAfter.Mode()&os.ModeSymlink != 0 || !os.SameFile(openedInfo, after) || !os.SameFile(after, pathAfter) || !matchesScannedFile(after, file.fp) {
		return "", changedFileError(file.rel)
	}
	sum := sha256.Sum256(buffer[:n])
	return hex.EncodeToString(sum[:]), nil
}

func matchesScannedFile(info os.FileInfo, expected plans.Fingerprint) bool {
	actual := plans.FingerprintFromInfo(info)
	return actual.Device == expected.Device && actual.Inode == expected.Inode && actual.Size == expected.Size && actual.ModTime == expected.ModTime
}

func changedFileError(rel string) error {
	return &plans.Error{Code: "file_changed", Message: "file changed during duplicate analysis; analyze again", RecoveryAction: "analyze_again", OperationID: rel}
}
