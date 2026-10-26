//go:build !darwin && !linux

package transactions

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"

	"github.com/electr1fy0/sorta/internal/plans"
)

// The non-Linux/non-Darwin fallback rechecks every path component around each
// path-based operation. Platforms with openat support use config_io_unix.go.
// The fallback deliberately fails if a path changes while it is being read or
// replaced; the handle-relative implementation is the strict native path.
func readRelativeConfigFile(ctx context.Context, root, rel string, limit int64) ([]byte, os.FileMode, error) {
	root, err := canonicalConfigRoot(root)
	if err != nil {
		return nil, 0, err
	}
	name := filepath.Join(root, filepath.FromSlash(rel))
	info, exists, err := inspectPath(root, rel)
	if err != nil {
		return nil, 0, err
	}
	if !exists {
		return nil, 0, os.ErrNotExist
	}
	if !info.Mode().IsRegular() {
		return nil, 0, txError("config_path_invalid", "config path must be a regular file")
	}
	if info.Size() > limit {
		return nil, 0, txError("config_too_large", fmt.Sprintf("config file exceeds the %d-byte read limit", limit))
	}
	if err := waitBoundary(ctx); err != nil {
		return nil, 0, err
	}
	f, err := os.Open(name)
	if errors.Is(err, os.ErrNotExist) {
		return nil, 0, os.ErrNotExist
	}
	if err != nil {
		return nil, 0, err
	}
	defer f.Close()
	opened, err := f.Stat()
	if err != nil {
		return nil, 0, err
	}
	if !opened.Mode().IsRegular() || !sameConfigIdentity(info, opened) {
		return nil, 0, txError("config_path_invalid", "config file changed while being opened")
	}
	data, err := readConfigBytes(ctx, f, limit)
	if err != nil {
		return nil, 0, err
	}
	after, err := f.Stat()
	if err != nil {
		return nil, 0, err
	}
	pathInfo, pathExists, err := inspectPath(root, rel)
	if err != nil {
		return nil, 0, err
	}
	if !pathExists || !sameConfigIdentity(opened, after) || !sameConfigIdentity(after, pathInfo) {
		return nil, 0, txError("file_changed", "config file changed while it was being read")
	}
	return data, after.Mode().Perm(), nil
}

func writeRelativeConfigFile(ctx context.Context, root, rel string, data []byte, mode os.FileMode, check func([]byte, bool) error) error {
	var err error
	root, err = canonicalConfigRoot(root)
	if err != nil {
		return err
	}
	if err := checkConfigParentTree(root, rel, true); err != nil {
		return err
	}
	name := filepath.Join(root, filepath.FromSlash(rel))
	parent := filepath.Dir(name)
	initial, initialFP, exists, err := readConfigPath(ctx, root, rel, maxRelativeConfigBytes)
	if err != nil {
		return err
	}
	if check != nil {
		if err := check(append([]byte(nil), initial...), exists); err != nil {
			return err
		}
	}
	if err := waitBoundary(ctx); err != nil {
		return err
	}
	temp, err := os.CreateTemp(parent, ".sorta-config-*.tmp")
	if err != nil {
		return err
	}
	tempName := temp.Name()
	defer os.Remove(tempName)
	if err := temp.Chmod(mode.Perm()); err != nil {
		_ = temp.Close()
		return err
	}
	n, err := temp.Write(data)
	if err == nil && n != len(data) {
		err = io.ErrShortWrite
	}
	if err != nil {
		_ = temp.Close()
		return err
	}
	if err := temp.Sync(); err != nil {
		_ = temp.Close()
		return err
	}
	if err := temp.Close(); err != nil {
		return err
	}
	if err := waitBoundary(ctx); err != nil {
		return err
	}
	current, currentFP, currentExists, err := readConfigPath(ctx, root, rel, maxRelativeConfigBytes)
	if err != nil {
		return err
	}
	if check != nil {
		if err := check(append([]byte(nil), current...), currentExists); err != nil {
			return err
		}
	}
	if err := checkConfigParentTree(root, rel, false); err != nil {
		return txErrorCause("parent_changed", "config parent directory changed during save", err)
	}
	latest, latestFP, latestExists, err := readConfigPath(ctx, root, rel, maxRelativeConfigBytes)
	if err != nil {
		return err
	}
	if currentExists != latestExists || currentFP != latestFP || !bytes.Equal(current, latest) {
		return txError("config_revision_conflict", "config changed during the atomic save; reload and review the newer text")
	}
	if check == nil && initialExistsAndChanged(initial, initialFP, exists, current, currentFP, currentExists) {
		return txError("config_revision_conflict", "config changed during the atomic save; reload and review the newer text")
	}
	if err := waitBoundary(ctx); err != nil {
		return err
	}
	if err := checkConfigParentTree(root, rel, false); err != nil {
		return txErrorCause("parent_changed", "config parent directory changed during save", err)
	}
	if currentExists {
		info, pathExists, err := inspectPath(root, rel)
		if err != nil {
			return err
		}
		if !pathExists || !sameConfigIdentityFromFingerprint(info, currentFP) {
			return txError("config_revision_conflict", "config changed during the atomic save; reload and review the newer text")
		}
	} else {
		if _, pathExists, err := inspectPath(root, rel); err != nil {
			return err
		} else if pathExists {
			return txError("config_revision_conflict", "config appeared during the atomic save; reload and review the newer text")
		}
	}
	if err := os.Rename(tempName, name); err != nil {
		return err
	}
	if err := syncDir(parent); err != nil {
		return err
	}
	if err := checkConfigParentTree(root, rel, false); err != nil {
		return txErrorCause("parent_changed", "config parent directory changed during save", err)
	}
	return nil
}

func readConfigPath(ctx context.Context, root, rel string, limit int64) ([]byte, plans.Fingerprint, bool, error) {
	data, _, err := readRelativeConfigFile(ctx, root, rel, limit)
	if errors.Is(err, os.ErrNotExist) {
		return nil, plans.Fingerprint{}, false, nil
	}
	if err != nil {
		return nil, plans.Fingerprint{}, false, err
	}
	fp, err := plans.Snapshot(filepath.Join(root, filepath.FromSlash(rel)), false)
	if err != nil {
		return nil, plans.Fingerprint{}, false, err
	}
	return data, fp, true, nil
}

func readConfigBytes(ctx context.Context, f *os.File, limit int64) ([]byte, error) {
	var out bytes.Buffer
	buffer := make([]byte, 32*1024)
	for {
		if err := waitBoundary(ctx); err != nil {
			return nil, err
		}
		remaining := limit + 1 - int64(out.Len())
		if remaining <= 0 {
			return nil, txError("config_too_large", fmt.Sprintf("config file exceeds the %d-byte read limit", limit))
		}
		readBuffer := buffer
		if int64(len(readBuffer)) > remaining {
			readBuffer = readBuffer[:int(remaining)]
		}
		n, err := f.Read(readBuffer)
		if n > 0 {
			_, _ = out.Write(readBuffer[:n])
			if int64(out.Len()) > limit {
				return nil, txError("config_too_large", fmt.Sprintf("config file exceeds the %d-byte read limit", limit))
			}
		}
		if errors.Is(err, io.EOF) {
			return out.Bytes(), nil
		}
		if err != nil {
			return nil, err
		}
	}
}

func checkConfigParentTree(root, rel string, create bool) error {
	parentRel := filepath.ToSlash(filepath.Dir(filepath.FromSlash(rel)))
	if parentRel == "." {
		parentRel = ""
	}
	if !create {
		if parentRel == "" {
			return nil
		}
		current := root
		for _, part := range strings.Split(parentRel, "/") {
			current = filepath.Join(current, part)
			info, err := os.Lstat(current)
			if err != nil {
				return err
			}
			if info.Mode()&os.ModeSymlink != 0 || !info.IsDir() {
				return txError("config_path_invalid", "config parent path is not a real directory")
			}
		}
		return nil
	}
	current := root
	if parentRel == "" {
		return nil
	}
	for _, part := range strings.Split(parentRel, "/") {
		current = filepath.Join(current, part)
		info, err := os.Lstat(current)
		if errors.Is(err, os.ErrNotExist) {
			if err := os.Mkdir(current, 0755); err != nil && !errors.Is(err, os.ErrExist) {
				return err
			}
			info, err = os.Lstat(current)
		}
		if err != nil {
			return err
		}
		if info.Mode()&os.ModeSymlink != 0 || !info.IsDir() {
			return txError("config_path_invalid", "config parent path is not a real directory")
		}
	}
	_, _, err := inspectPath(root, rel)
	if err != nil {
		return err
	}
	return nil
}

func sameConfigIdentity(a, b os.FileInfo) bool {
	return plans.FingerprintFromInfo(a) == plans.FingerprintFromInfo(b)
}

func sameConfigIdentityFromFingerprint(info os.FileInfo, fp plans.Fingerprint) bool {
	return plans.FingerprintFromInfo(info) == fp
}

func canonicalConfigRoot(root string) (string, error) {
	abs, err := filepath.Abs(root)
	if err != nil {
		return "", err
	}
	info, err := os.Lstat(abs)
	if err != nil {
		return "", txErrorCause("invalid_root", "config root is unavailable", err)
	}
	if info.Mode()&os.ModeSymlink != 0 || !info.IsDir() {
		return "", txError("invalid_root", "config root must be a real directory")
	}
	resolved, err := filepath.EvalSymlinks(abs)
	if err != nil {
		return "", txErrorCause("invalid_root", "config root is unavailable", err)
	}
	return filepath.Clean(resolved), nil
}

func initialExistsAndChanged(initial []byte, initialFP plans.Fingerprint, initialExists bool, current []byte, currentFP plans.Fingerprint, currentExists bool) bool {
	return initialExists != currentExists || initialFP != currentFP || !bytes.Equal(initial, current)
}
