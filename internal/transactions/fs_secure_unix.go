//go:build darwin || linux

package transactions

import (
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

const noFollowDirectoryFlags = unix.O_RDONLY | unix.O_DIRECTORY | unix.O_CLOEXEC | unix.O_NOFOLLOW

func openAbsoluteDirectory(name string, expected map[string]plans.Fingerprint) (int, error) {
	clean := filepath.Clean(name)
	if !filepath.IsAbs(clean) {
		return -1, txError("invalid_root", "filesystem root must be absolute")
	}
	fd, err := unix.Open(string(filepath.Separator), noFollowDirectoryFlags, 0)
	if err != nil {
		return -1, err
	}
	current := string(filepath.Separator)
	parts := strings.Split(strings.TrimPrefix(clean, current), string(filepath.Separator))
	for _, part := range parts {
		if part == "" || part == "." {
			continue
		}
		next, err := unix.Openat(fd, part, noFollowDirectoryFlags, 0)
		if err != nil {
			_ = unix.Close(fd)
			return -1, err
		}
		_ = unix.Close(fd)
		fd = next
		current = filepath.Join(current, part)
		if err := checkDirectoryFD(fd, current, expected, true); err != nil {
			_ = unix.Close(fd)
			return -1, err
		}
	}
	if err := checkDirectoryFD(fd, "", expected, true); err != nil {
		_ = unix.Close(fd)
		return -1, err
	}
	return fd, nil
}

func openDirectoryRelative(root, rel string, expected map[string]plans.Fingerprint) (int, error) {
	fd, err := openAbsoluteDirectory(root, nil)
	if err != nil {
		return -1, err
	}
	if err := checkDirectoryFD(fd, "", expected, true); err != nil {
		_ = unix.Close(fd)
		return -1, err
	}
	if rel == "" {
		return fd, nil
	}
	if err := plans.ValidateRelative(rel); err != nil {
		_ = unix.Close(fd)
		return -1, err
	}
	current := ""
	for _, part := range strings.Split(rel, "/") {
		next, err := unix.Openat(fd, part, noFollowDirectoryFlags, 0)
		if err != nil {
			_ = unix.Close(fd)
			return -1, txErrorCause("unsafe_path", fmt.Sprintf("cannot safely open directory %q", rel), err)
		}
		_ = unix.Close(fd)
		fd = next
		if current == "" {
			current = part
		} else {
			current += "/" + part
		}
		if err := checkDirectoryFD(fd, current, expected, true); err != nil {
			_ = unix.Close(fd)
			return -1, err
		}
	}
	return fd, nil
}

func checkDirectoryFD(fd int, rel string, expected map[string]plans.Fingerprint, compare bool) error {
	var stat unix.Stat_t
	if err := unix.Fstat(fd, &stat); err != nil {
		return err
	}
	if stat.Mode&unix.S_IFMT != unix.S_IFDIR {
		return txError("invalid_parent", fmt.Sprintf("path %q is not a directory", rel))
	}
	if compare {
		want, ok := expected[rel]
		if ok && (uint64(stat.Dev) != want.Device || uint64(stat.Ino) != want.Inode) {
			return txError("parent_changed", fmt.Sprintf("directory %q changed after validation", rel))
		}
	}
	return nil
}

func openParentRelative(root, rel string, expected map[string]plans.Fingerprint) (int, string, error) {
	if err := plans.ValidateRelative(rel); err != nil {
		return -1, "", err
	}
	parent := path.Dir(rel)
	if parent == "." {
		parent = ""
	}
	fd, err := openDirectoryRelative(root, parent, expected)
	if err != nil {
		return -1, "", err
	}
	return fd, path.Base(rel), nil
}

func securePathExists(root, rel string, expected map[string]plans.Fingerprint) (bool, os.FileMode, error) {
	parentFD, base, err := openParentRelative(root, rel, expected)
	if err != nil {
		if errors.Is(err, unix.ENOENT) {
			return false, 0, nil
		}
		return false, 0, err
	}
	defer unix.Close(parentFD)
	var stat unix.Stat_t
	err = unix.Fstatat(parentFD, base, &stat, unix.AT_SYMLINK_NOFOLLOW)
	if errors.Is(err, unix.ENOENT) {
		return false, 0, nil
	}
	if err != nil {
		return false, 0, err
	}
	if stat.Mode&unix.S_IFMT == unix.S_IFLNK {
		return true, fileModeFromUnix(uint32(stat.Mode)), txError("symlink_path", fmt.Sprintf("path %q is a symbolic link", rel))
	}
	return true, fileModeFromUnix(uint32(stat.Mode)), nil
}

func fileModeFromUnix(mode uint32) os.FileMode {
	out := os.FileMode(mode & 0o777)
	switch mode & unix.S_IFMT {
	case unix.S_IFDIR:
		out |= os.ModeDir
	case unix.S_IFLNK:
		out |= os.ModeSymlink
	case unix.S_IFIFO:
		out |= os.ModeNamedPipe
	case unix.S_IFSOCK:
		out |= os.ModeSocket
	case unix.S_IFCHR:
		out |= os.ModeDevice | os.ModeCharDevice
	case unix.S_IFBLK:
		out |= os.ModeDevice
	}
	return out
}

func secureReadFile(root, rel string) ([]byte, error) {
	parentFD, base, err := openParentRelative(root, rel, nil)
	if err != nil {
		return nil, err
	}
	defer unix.Close(parentFD)
	fd, err := unix.Openat(parentFD, base, unix.O_RDONLY|unix.O_CLOEXEC|unix.O_NOFOLLOW|unix.O_NONBLOCK, 0)
	if err != nil {
		return nil, err
	}
	file := os.NewFile(uintptr(fd), base)
	defer file.Close()
	return io.ReadAll(file)
}

func createEmptyRelative(root, rel string, expected map[string]plans.Fingerprint) error {
	parentFD, base, err := openParentRelative(root, rel, expected)
	if err != nil {
		return err
	}
	defer unix.Close(parentFD)
	fd, err := unix.Openat(parentFD, base, unix.O_WRONLY|unix.O_CREAT|unix.O_EXCL|unix.O_CLOEXEC|unix.O_NOFOLLOW, 0600)
	if err != nil {
		return err
	}
	file := os.NewFile(uintptr(fd), base)
	if err := file.Sync(); err != nil {
		_ = file.Close()
		return err
	}
	if err := file.Close(); err != nil {
		return err
	}
	return unix.Fsync(parentFD)
}

func appendRelative(root, rel string, data []byte, expected map[string]plans.Fingerprint) error {
	parentFD, base, err := openParentRelative(root, rel, expected)
	if err != nil {
		return err
	}
	defer unix.Close(parentFD)
	fd, err := unix.Openat(parentFD, base, unix.O_WRONLY|unix.O_APPEND|unix.O_CLOEXEC|unix.O_NOFOLLOW, 0)
	if err != nil {
		return err
	}
	var stat unix.Stat_t
	if err := unix.Fstat(fd, &stat); err != nil {
		_ = unix.Close(fd)
		return err
	}
	if stat.Mode&unix.S_IFMT != unix.S_IFREG {
		_ = unix.Close(fd)
		return txError("malformed_journal", "transaction event log is not a regular file")
	}
	file := os.NewFile(uintptr(fd), base)
	n, writeErr := file.Write(data)
	if writeErr == nil && n != len(data) {
		writeErr = io.ErrShortWrite
	}
	if writeErr != nil {
		_ = file.Close()
		return writeErr
	}
	if err := file.Sync(); err != nil {
		_ = file.Close()
		return err
	}
	return file.Close()
}

func truncateRelative(root, rel string, size int64, expected map[string]plans.Fingerprint) error {
	if size < 0 {
		return txError("malformed_journal", "transaction event log has an invalid truncate offset")
	}
	parentFD, base, err := openParentRelative(root, rel, expected)
	if err != nil {
		return err
	}
	defer unix.Close(parentFD)
	fd, err := unix.Openat(parentFD, base, unix.O_RDWR|unix.O_CLOEXEC|unix.O_NOFOLLOW, 0)
	if err != nil {
		return err
	}
	file := os.NewFile(uintptr(fd), base)
	var stat unix.Stat_t
	if err := unix.Fstat(fd, &stat); err != nil {
		_ = file.Close()
		return err
	}
	if stat.Mode&unix.S_IFMT != unix.S_IFREG || size > stat.Size {
		_ = file.Close()
		return txError("malformed_journal", "transaction event log cannot be safely truncated")
	}
	if err := file.Truncate(size); err != nil {
		_ = file.Close()
		return err
	}
	if err := file.Sync(); err != nil {
		_ = file.Close()
		return err
	}
	if err := file.Close(); err != nil {
		return err
	}
	return unix.Fsync(parentFD)
}

func secureReadDir(root, rel string) ([]os.DirEntry, error) {
	fd, err := openDirectoryRelative(root, rel, nil)
	if err != nil {
		return nil, err
	}
	file := os.NewFile(uintptr(fd), rel)
	defer file.Close()
	return file.ReadDir(-1)
}

func secureSnapshot(root, rel string, hash bool, expected map[string]plans.Fingerprint) (plans.Fingerprint, os.FileMode, error) {
	return secureSnapshotContext(context.Background(), root, rel, hash, expected)
}

func secureSnapshotContext(ctx context.Context, root, rel string, hash bool, expected map[string]plans.Fingerprint) (plans.Fingerprint, os.FileMode, error) {
	parentFD, base, err := openParentRelative(root, rel, expected)
	if err != nil {
		return plans.Fingerprint{}, 0, err
	}
	defer unix.Close(parentFD)
	fd, err := unix.Openat(parentFD, base, unix.O_RDONLY|unix.O_CLOEXEC|unix.O_NOFOLLOW|unix.O_NONBLOCK, 0)
	if err != nil {
		return plans.Fingerprint{}, 0, err
	}
	file := os.NewFile(uintptr(fd), base)
	defer file.Close()
	fp, err := plans.SnapshotFileContext(ctx, file, hash)
	if err != nil {
		return plans.Fingerprint{}, 0, err
	}
	info, err := file.Stat()
	if err != nil {
		return plans.Fingerprint{}, 0, err
	}
	if info.Mode()&os.ModeSymlink != 0 {
		return plans.Fingerprint{}, 0, txError("symlink_path", fmt.Sprintf("path %q is a symbolic link", rel))
	}
	return fp, info.Mode(), nil
}

func secureRename(root, oldRel, newRel string, expected map[string]plans.Fingerprint, fileExpected plans.Fingerprint) error {
	oldFD, oldBase, err := openParentRelative(root, oldRel, expected)
	if err != nil {
		return err
	}
	defer unix.Close(oldFD)
	newFD, newBase, err := openParentRelative(root, newRel, expected)
	if err != nil {
		return err
	}
	defer unix.Close(newFD)
	fd, err := unix.Openat(oldFD, oldBase, unix.O_RDONLY|unix.O_CLOEXEC|unix.O_NOFOLLOW|unix.O_NONBLOCK, 0)
	if err != nil {
		return err
	}
	file := os.NewFile(uintptr(fd), oldBase)
	actual, statErr := plans.SnapshotFile(file, fileExpected.SHA256 != "")
	closeErr := file.Close()
	if statErr != nil {
		return statErr
	}
	if closeErr != nil {
		return closeErr
	}
	if !equalFingerprint(fileExpected, actual, fileExpected.SHA256 != "") {
		return txError("file_changed", fmt.Sprintf("file at %q changed immediately before moving", oldRel))
	}
	return renameAtExclusive(oldFD, oldBase, newFD, newBase)
}

func secureMkdir(root, rel string, mode os.FileMode, expected map[string]plans.Fingerprint) (plans.Fingerprint, error) {
	parentFD, base, err := openParentRelative(root, rel, expected)
	if err != nil {
		return plans.Fingerprint{}, err
	}
	defer unix.Close(parentFD)
	if err := unix.Mkdirat(parentFD, base, uint32(mode.Perm())); err != nil {
		return plans.Fingerprint{}, err
	}
	if err := unix.Fsync(parentFD); err != nil {
		return plans.Fingerprint{}, err
	}
	fd, err := unix.Openat(parentFD, base, noFollowDirectoryFlags, 0)
	if err != nil {
		return plans.Fingerprint{}, err
	}
	file := os.NewFile(uintptr(fd), base)
	defer file.Close()
	info, err := file.Stat()
	if err != nil {
		return plans.Fingerprint{}, err
	}
	return plans.FingerprintFromInfo(info), nil
}

func secureRmdir(root, rel string, expected plans.Fingerprint, parents map[string]plans.Fingerprint) error {
	parentFD, base, err := openParentRelative(root, rel, parents)
	if err != nil {
		return err
	}
	defer unix.Close(parentFD)
	fd, err := unix.Openat(parentFD, base, noFollowDirectoryFlags, 0)
	if err != nil {
		return err
	}
	file := os.NewFile(uintptr(fd), base)
	info, statErr := file.Stat()
	closeErr := file.Close()
	if statErr != nil {
		return statErr
	}
	if closeErr != nil {
		return closeErr
	}
	actual := plans.FingerprintFromInfo(info)
	if !directoryIdentityEqual(expected, actual) {
		return txError("directory_changed", fmt.Sprintf("directory %q changed before removal", rel))
	}
	if err := unix.Unlinkat(parentFD, base, unix.AT_REMOVEDIR); err != nil {
		return err
	}
	return unix.Fsync(parentFD)
}

func secureRemoveFile(root, rel string, expected plans.Fingerprint, parents map[string]plans.Fingerprint) error {
	parentFD, base, err := openParentRelative(root, rel, parents)
	if err != nil {
		return err
	}
	defer unix.Close(parentFD)
	fd, err := unix.Openat(parentFD, base, unix.O_RDONLY|unix.O_CLOEXEC|unix.O_NOFOLLOW, 0)
	if err != nil {
		return err
	}
	file := os.NewFile(uintptr(fd), base)
	actual, statErr := plans.SnapshotFile(file, expected.SHA256 != "")
	closeErr := file.Close()
	if statErr != nil {
		return statErr
	}
	if closeErr != nil {
		return closeErr
	}
	if !equalFingerprint(expected, actual, expected.SHA256 != "") {
		return txError("file_changed", fmt.Sprintf("file at %q changed before removal", rel))
	}
	if err := unix.Unlinkat(parentFD, base, 0); err != nil {
		return err
	}
	return unix.Fsync(parentFD)
}

func secureDirectoryEmpty(root, rel string, expected plans.Fingerprint, parents map[string]plans.Fingerprint) (bool, error) {
	parentFD, base, err := openParentRelative(root, rel, parents)
	if err != nil {
		return false, err
	}
	defer unix.Close(parentFD)
	fd, err := unix.Openat(parentFD, base, noFollowDirectoryFlags, 0)
	if err != nil {
		return false, err
	}
	file := os.NewFile(uintptr(fd), base)
	defer file.Close()
	info, err := file.Stat()
	if err != nil {
		return false, err
	}
	if !directoryIdentityEqual(expected, plans.FingerprintFromInfo(info)) {
		return false, txError("directory_changed", fmt.Sprintf("directory %q changed", rel))
	}
	entries, err := file.ReadDir(1)
	if errors.Is(err, io.EOF) {
		return true, nil
	}
	if err != nil {
		return false, err
	}
	return len(entries) == 0, nil
}

func secureSyncParent(root, rel string, expected map[string]plans.Fingerprint) error {
	fd, _, err := openParentRelative(root, rel, expected)
	if err != nil {
		return err
	}
	defer unix.Close(fd)
	return unix.Fsync(fd)
}

func ensureRelativeDirectory(root, rel string, mode os.FileMode, device uint64, expected map[string]plans.Fingerprint) error {
	fp, _, err := secureSnapshot(root, rel, false, expected)
	if err == nil {
		if device != 0 && fp.Device != device {
			return txError("cross_volume", fmt.Sprintf("transaction storage path %q is on another volume", rel))
		}
		return nil
	}
	if !errors.Is(err, unix.ENOENT) {
		return err
	}
	if _, err := secureMkdir(root, rel, mode, expected); err != nil {
		if !errors.Is(err, unix.EEXIST) {
			return err
		}
	}
	fp, modeFound, err := secureSnapshot(root, rel, false, expected)
	if err != nil {
		return err
	}
	if !modeFound.IsDir() {
		return txError("invalid_transaction_storage", fmt.Sprintf("transaction storage path %q is not a directory", rel))
	}
	if device != 0 && fp.Device != device {
		return txError("cross_volume", fmt.Sprintf("transaction storage path %q is on another volume", rel))
	}
	return nil
}

func atomicWriteRelative(root, rel string, data []byte, expected map[string]plans.Fingerprint) error {
	parentFD, base, err := openParentRelative(root, rel, expected)
	if err != nil {
		return err
	}
	defer unix.Close(parentFD)
	var existing unix.Stat_t
	if err := unix.Fstatat(parentFD, base, &existing, unix.AT_SYMLINK_NOFOLLOW); err == nil {
		if existing.Mode&unix.S_IFMT != unix.S_IFREG {
			return txError("malformed_journal", "transaction journal is not a regular file")
		}
	} else if !errors.Is(err, unix.ENOENT) {
		return err
	}
	tmpID, err := newID()
	if err != nil {
		return err
	}
	tmp := ".journal-" + tmpID + ".tmp"
	fd, err := unix.Openat(parentFD, tmp, unix.O_WRONLY|unix.O_CREAT|unix.O_EXCL|unix.O_CLOEXEC|unix.O_NOFOLLOW, 0600)
	if err != nil {
		return err
	}
	file := os.NewFile(uintptr(fd), tmp)
	if _, err := file.Write(data); err != nil {
		_ = file.Close()
		_ = unix.Unlinkat(parentFD, tmp, 0)
		return err
	}
	if err := file.Sync(); err != nil {
		_ = file.Close()
		_ = unix.Unlinkat(parentFD, tmp, 0)
		return err
	}
	if err := file.Close(); err != nil {
		_ = unix.Unlinkat(parentFD, tmp, 0)
		return err
	}
	if err := unix.Renameat(parentFD, tmp, parentFD, base); err != nil {
		_ = unix.Unlinkat(parentFD, tmp, 0)
		return err
	}
	return unix.Fsync(parentFD)
}
