//go:build darwin || linux

package transactions

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"strings"

	"github.com/electr1fy0/sorta/internal/plans"
	"golang.org/x/sys/unix"
)

type configFileState struct {
	data   []byte
	mode   os.FileMode
	fp     plans.Fingerprint
	exists bool
}

func readRelativeConfigFile(ctx context.Context, root, rel string, limit int64) ([]byte, os.FileMode, error) {
	parentFD, leaf, _, err := openConfigParent(root, rel, false)
	if err != nil {
		return nil, 0, configIOError(err)
	}
	defer unix.Close(parentFD)
	state, err := readConfigFileAt(ctx, parentFD, leaf, limit)
	if err != nil {
		return nil, 0, err
	}
	if !state.exists {
		return nil, 0, os.ErrNotExist
	}
	return state.data, state.mode, nil
}

func writeRelativeConfigFile(ctx context.Context, root, rel string, data []byte, mode os.FileMode, check func([]byte, bool) error) error {
	parentFD, leaf, parentRel, err := openConfigParent(root, rel, true)
	if err != nil {
		return configIOError(err)
	}
	defer unix.Close(parentFD)

	initial, err := readConfigFileAt(ctx, parentFD, leaf, maxRelativeConfigBytes)
	if err != nil {
		return err
	}
	if check != nil {
		if err := check(append([]byte(nil), initial.data...), initial.exists); err != nil {
			return err
		}
	}
	if err := waitBoundary(ctx); err != nil {
		return err
	}

	id, err := newID()
	if err != nil {
		return err
	}
	temp := ".sorta-config-" + id + ".tmp"
	tempFD, err := unix.Openat(parentFD, temp, unix.O_WRONLY|unix.O_CREAT|unix.O_EXCL|unix.O_CLOEXEC|unix.O_NOFOLLOW, 0600)
	if err != nil {
		return err
	}
	tempFile := os.NewFile(uintptr(tempFD), temp)
	tempExists := true
	defer func() {
		if tempExists {
			_ = unix.Unlinkat(parentFD, temp, 0)
		}
	}()
	n, writeErr := tempFile.Write(data)
	if writeErr == nil && n != len(data) {
		writeErr = io.ErrShortWrite
	}
	if writeErr != nil {
		_ = tempFile.Close()
		return writeErr
	}
	if err := tempFile.Chmod(mode.Perm()); err != nil {
		_ = tempFile.Close()
		return err
	}
	if err := tempFile.Sync(); err != nil {
		_ = tempFile.Close()
		return err
	}
	if err := tempFile.Close(); err != nil {
		return err
	}
	if err := waitBoundary(ctx); err != nil {
		return err
	}

	// The revision callback runs on freshly read bytes immediately before the
	// final identity checks and same-parent replacement.
	current, err := readConfigFileAt(ctx, parentFD, leaf, maxRelativeConfigBytes)
	if err != nil {
		return err
	}
	if check != nil {
		if err := check(append([]byte(nil), current.data...), current.exists); err != nil {
			return err
		}
	}
	if err := waitBoundary(ctx); err != nil {
		return err
	}
	if err := verifyConfigParentIdentity(root, parentRel, parentFD); err != nil {
		return err
	}
	latest, err := readConfigFileAt(ctx, parentFD, leaf, maxRelativeConfigBytes)
	if err != nil {
		return err
	}
	if latest.exists != current.exists || latest.fp != current.fp || !bytes.Equal(latest.data, current.data) {
		return txError("config_revision_conflict", "config changed during the atomic save; reload and review the newer text")
	}
	if err := waitBoundary(ctx); err != nil {
		return err
	}
	if err := verifyConfigParentIdentity(root, parentRel, parentFD); err != nil {
		return err
	}
	if current.exists {
		if err := unix.Renameat(parentFD, temp, parentFD, leaf); err != nil {
			return fmt.Errorf("atomically replace relative config: %w", err)
		}
	} else if err := renameAtExclusive(parentFD, temp, parentFD, leaf); err != nil {
		return fmt.Errorf("atomically create relative config: %w", err)
	}
	tempExists = false
	if err := unix.Fsync(parentFD); err != nil {
		return fmt.Errorf("sync relative config parent: %w", err)
	}
	if err := verifyConfigParentIdentity(root, parentRel, parentFD); err != nil {
		return err
	}
	return nil
}

func openConfigParent(root, rel string, create bool) (parentFD int, leaf, parentRel string, err error) {
	if err := validateConfigIOPath(rel); err != nil {
		return -1, "", "", err
	}
	rootAbs, err := canonicalConfigRoot(root)
	if err != nil {
		return -1, "", "", err
	}
	parentRel = path.Dir(rel)
	if parentRel == "." {
		parentRel = ""
	}
	parentFD, err = openOrCreateConfigDirectory(rootAbs, parentRel, create)
	if err != nil {
		return -1, "", "", err
	}
	return parentFD, path.Base(rel), parentRel, nil
}

func openOrCreateConfigDirectory(root, rel string, create bool) (int, error) {
	fd, err := openAbsoluteDirectory(root, nil)
	if err != nil {
		return -1, err
	}
	if rel == "" {
		return fd, nil
	}
	current := ""
	for _, component := range strings.Split(rel, "/") {
		if component == "" || component == "." || component == ".." {
			_ = unix.Close(fd)
			return -1, txError("invalid_path", "config parent path is not canonical")
		}
		next, openErr := unix.Openat(fd, component, noFollowDirectoryFlags, 0)
		if errors.Is(openErr, unix.ENOENT) && create {
			mkdirErr := unix.Mkdirat(fd, component, 0755)
			if mkdirErr != nil && !errors.Is(mkdirErr, unix.EEXIST) {
				_ = unix.Close(fd)
				return -1, mkdirErr
			}
			if mkdirErr == nil {
				if err := unix.Fsync(fd); err != nil {
					_ = unix.Close(fd)
					return -1, err
				}
			}
			next, openErr = unix.Openat(fd, component, noFollowDirectoryFlags, 0)
		}
		if openErr != nil {
			_ = unix.Close(fd)
			if errors.Is(openErr, unix.ELOOP) {
				return -1, txError("config_path_invalid", "config parent path contains a symbolic link")
			}
			if errors.Is(openErr, unix.ENOTDIR) {
				return -1, txError("config_path_invalid", "config parent path contains a non-directory")
			}
			return -1, openErr
		}
		_ = unix.Close(fd)
		fd = next
		if current == "" {
			current = component
		} else {
			current += "/" + component
		}
		if err := checkDirectoryFD(fd, current, nil, false); err != nil {
			_ = unix.Close(fd)
			return -1, err
		}
	}
	return fd, nil
}

func readConfigFileAt(ctx context.Context, parentFD int, leaf string, limit int64) (configFileState, error) {
	fd, err := unix.Openat(parentFD, leaf, unix.O_RDONLY|unix.O_CLOEXEC|unix.O_NOFOLLOW|unix.O_NONBLOCK, 0)
	if errors.Is(err, unix.ENOENT) {
		return configFileState{}, nil
	}
	if errors.Is(err, unix.ELOOP) {
		return configFileState{}, txError("config_path_invalid", "config file cannot be a symbolic link")
	}
	if err != nil {
		return configFileState{}, err
	}
	file := os.NewFile(uintptr(fd), leaf)
	defer file.Close()
	before, err := file.Stat()
	if err != nil {
		return configFileState{}, err
	}
	if !before.Mode().IsRegular() {
		return configFileState{}, txError("config_path_invalid", "config path must be a regular file")
	}
	if before.Size() > limit {
		return configFileState{}, txError("config_too_large", fmt.Sprintf("config file exceeds the %d-byte read limit", limit))
	}
	beforeFP := plans.FingerprintFromInfo(before)
	data := make([]byte, 0, min(int64(before.Size()), limit))
	buffer := make([]byte, 32*1024)
	for {
		if err := waitBoundary(ctx); err != nil {
			return configFileState{}, err
		}
		remaining := limit + 1 - int64(len(data))
		if remaining <= 0 {
			return configFileState{}, txError("config_too_large", fmt.Sprintf("config file exceeds the %d-byte read limit", limit))
		}
		readBuffer := buffer
		if int64(len(readBuffer)) > remaining {
			readBuffer = readBuffer[:int(remaining)]
		}
		n, readErr := file.Read(readBuffer)
		if n > 0 {
			data = append(data, readBuffer[:n]...)
			if int64(len(data)) > limit {
				return configFileState{}, txError("config_too_large", fmt.Sprintf("config file exceeds the %d-byte read limit", limit))
			}
		}
		if errors.Is(readErr, io.EOF) {
			break
		}
		if readErr != nil {
			return configFileState{}, readErr
		}
	}
	after, err := file.Stat()
	if err != nil {
		return configFileState{}, err
	}
	afterFP := plans.FingerprintFromInfo(after)
	if beforeFP != afterFP {
		return configFileState{}, txError("file_changed", "config file changed while it was being read")
	}
	if err := waitBoundary(ctx); err != nil {
		return configFileState{}, err
	}
	return configFileState{data: data, mode: after.Mode().Perm(), fp: afterFP, exists: true}, nil
}

func verifyConfigParentIdentity(root, rel string, parentFD int) error {
	canonical, err := canonicalConfigRoot(root)
	if err != nil {
		return txErrorCause("parent_changed", "config root changed during save", err)
	}
	currentFD, err := openDirectoryRelative(canonical, rel, nil)
	if err != nil {
		return txErrorCause("parent_changed", "config parent directory changed during save", err)
	}
	defer unix.Close(currentFD)
	var expected, actual unix.Stat_t
	if err := unix.Fstat(parentFD, &expected); err != nil {
		return err
	}
	if err := unix.Fstat(currentFD, &actual); err != nil {
		return err
	}
	if expected.Dev != actual.Dev || expected.Ino != actual.Ino {
		return txError("parent_changed", "config parent directory changed during save")
	}
	return nil
}

// canonicalConfigRoot resolves aliases in ancestors such as macOS's /var
// symlink, while rejecting a symlink at the selected root itself. All later
// traversal is handle-relative and does not follow links below this boundary.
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

func configIOError(err error) error {
	if errors.Is(err, unix.ENOENT) || errors.Is(err, os.ErrNotExist) {
		return os.ErrNotExist
	}
	if errors.Is(err, unix.ELOOP) {
		return txError("config_path_invalid", "config path contains a symbolic link")
	}
	return err
}
