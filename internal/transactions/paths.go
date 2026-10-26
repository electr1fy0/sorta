package transactions

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/electr1fy0/sorta/internal/plans"
)

func newID() (string, error) {
	b := make([]byte, 16)
	if _, err := rand.Read(b); err != nil {
		return "", err
	}
	return hex.EncodeToString(b), nil
}

func validID(id string) bool {
	if len(id) == 0 || len(id) > 128 || id == "." || id == ".." {
		return false
	}
	for _, r := range id {
		if !(r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || r >= '0' && r <= '9' || r == '-' || r == '_') {
			return false
		}
	}
	return true
}

func canonicalRoot(root string) (string, plans.Fingerprint, error) {
	if strings.TrimSpace(root) == "" {
		return "", plans.Fingerprint{}, txError("invalid_root", "root cannot be empty")
	}
	abs, err := filepath.Abs(root)
	if err != nil {
		return "", plans.Fingerprint{}, err
	}
	info, err := os.Lstat(abs)
	if err != nil {
		return "", plans.Fingerprint{}, txErrorCause("root_unavailable", fmt.Sprintf("cannot access root %q", abs), err)
	}
	if info.Mode()&os.ModeSymlink != 0 || !info.IsDir() {
		return "", plans.Fingerprint{}, txError("invalid_root", "root must be a real directory, not a symbolic link")
	}
	resolved, err := filepath.EvalSymlinks(abs)
	if err != nil {
		return "", plans.Fingerprint{}, err
	}
	if err := plans.ValidateOrganizationRoot(resolved); err != nil {
		return "", plans.Fingerprint{}, err
	}
	if err := validateRootVolume(resolved); err != nil {
		return "", plans.Fingerprint{}, err
	}
	fp, err := plans.Snapshot(resolved, false)
	if err != nil {
		return "", plans.Fingerprint{}, err
	}
	return filepath.Clean(resolved), fp, nil
}

func equalFingerprint(a, b plans.Fingerprint, requireHash bool) bool {
	if a.Device != b.Device || a.Inode != b.Inode || a.Size != b.Size || a.ModTime != b.ModTime {
		return false
	}
	return !requireHash || a.SHA256 == b.SHA256
}

func rootIdentityEqual(a, b plans.Fingerprint) bool {
	if a.Device != 0 && a.Inode != 0 && b.Device != 0 && b.Inode != 0 {
		return a.Device == b.Device && a.Inode == b.Inode
	}
	return equalFingerprint(a, b, false)
}

func directoryIdentityEqual(a, b plans.Fingerprint) bool {
	if a.Device != 0 && a.Inode != 0 && b.Device != 0 && b.Inode != 0 {
		return a.Device == b.Device && a.Inode == b.Inode
	}
	return a.Device == b.Device && a.Inode == b.Inode
}

func sameObject(a, b plans.Fingerprint) bool {
	if a.Device != 0 && a.Inode != 0 && b.Device != 0 && b.Inode != 0 {
		return a.Device == b.Device && a.Inode == b.Inode
	}
	if a.SHA256 != "" && b.SHA256 != "" {
		return a.Size == b.Size && a.SHA256 == b.SHA256
	}
	return equalFingerprint(a, b, false)
}

func txError(code, message string) *plans.Error {
	return &plans.Error{Code: code, Message: message}
}

func txErrorCause(code, message string, cause error) error {
	if cause == nil {
		return txError(code, message)
	}
	return fmt.Errorf("%w: %w", txError(code, message), cause)
}

func (s *Store) configuredDataDir() (string, error) {
	base, err := os.UserConfigDir()
	if err != nil {
		return "", err
	}
	return filepath.Join(base, "sorta"), nil
}

var processMutationGate = make(chan struct{}, 1)

func init() { processMutationGate <- struct{}{} }

func (s *Store) acquireMutation(ctx context.Context) (func(), error) {
	select {
	case <-ctx.Done():
		return nil, ctx.Err()
	case <-processMutationGate:
	}
	dataDir, err := s.configuredDataDir()
	if err != nil {
		processMutationGate <- struct{}{}
		return nil, err
	}
	releaseFile, err := acquireFileLock(ctx, dataDir)
	if err != nil {
		processMutationGate <- struct{}{}
		return nil, err
	}
	return func() {
		releaseFile()
		processMutationGate <- struct{}{}
	}, nil
}

func pathOnRoot(root, rel string) string {
	return filepath.Join(root, filepath.FromSlash(rel))
}

func internalPathAllowed(rel string) bool {
	return rel == ".sorta/holding" || strings.HasPrefix(rel, ".sorta/holding/")
}

func validateOperationPath(rel string, allowHolding bool) error {
	if err := plans.ValidateRelative(rel); err != nil {
		return err
	}
	if isOpaquePackagePath(rel) {
		return txError("opaque_package", fmt.Sprintf("path %q is inside or names an opaque package", rel))
	}
	first := rel
	if slash := strings.IndexByte(first, '/'); slash >= 0 {
		first = first[:slash]
	}
	if strings.EqualFold(first, ".sorta") {
		if allowHolding && internalPathAllowed(rel) {
			return nil
		}
		return txError("reserved_path", fmt.Sprintf("path %q is reserved for transaction data", rel))
	}
	return nil
}

func isOpaquePackagePath(rel string) bool {
	packages := map[string]bool{
		".app": true, ".photoslibrary": true, ".photolibrary": true,
		".bundle": true, ".framework": true, ".pkg": true,
		".rtfd": true, ".xcassets": true, ".xcodeproj": true,
		".xcworkspace": true, ".sparsebundle": true, ".playground": true,
	}
	for _, component := range strings.Split(rel, "/") {
		if packages[strings.ToLower(filepath.Ext(component))] {
			return true
		}
	}
	return false
}

// inspectPath walks every component with Lstat. Existing symbolic-link
// parents are rejected before any operation can traverse them.
func inspectPath(root, rel string) (os.FileInfo, bool, error) {
	if err := plans.ValidateRelative(rel); err != nil {
		return nil, false, err
	}
	current := root
	parts := strings.Split(rel, "/")
	for i, part := range parts {
		current = filepath.Join(current, part)
		info, err := os.Lstat(current)
		if errors.Is(err, os.ErrNotExist) {
			return nil, false, nil
		}
		if err != nil {
			return nil, false, err
		}
		if info.Mode()&os.ModeSymlink != 0 {
			return nil, false, txError("symlink_path", fmt.Sprintf("path %q contains a symbolic link", rel))
		}
		if i < len(parts)-1 && !info.IsDir() {
			return nil, false, txError("invalid_parent", fmt.Sprintf("parent of %q is not a directory", rel))
		}
	}
	return mustLstat(current)
}

func mustLstat(name string) (os.FileInfo, bool, error) {
	info, err := os.Lstat(name)
	if errors.Is(err, os.ErrNotExist) {
		return nil, false, nil
	}
	return info, err == nil, err
}

func parentRel(rel string) string {
	parent := filepath.ToSlash(filepath.Dir(filepath.FromSlash(rel)))
	if parent == "." {
		return ""
	}
	return parent
}

func ancestorDirs(rel string) []string {
	parent := parentRel(rel)
	if parent == "" {
		return []string{""}
	}
	parts := strings.Split(parent, "/")
	out := []string{""}
	current := ""
	for _, part := range parts {
		if current == "" {
			current = part
		} else {
			current += "/" + part
		}
		out = append(out, current)
	}
	return out
}

func verifyParent(root, rel string, expected map[string]plans.Fingerprint) error {
	for _, parent := range ancestorDirs(rel) {
		name := root
		if parent != "" {
			name = pathOnRoot(root, parent)
		}
		info, err := os.Lstat(name)
		if err != nil {
			return txErrorCause("parent_changed", fmt.Sprintf("parent directory %q is unavailable", parent), err)
		}
		if info.Mode()&os.ModeSymlink != 0 || !info.IsDir() {
			return txError("parent_changed", fmt.Sprintf("parent directory %q is no longer a real directory", parent))
		}
		actual, err := plans.Snapshot(name, false)
		if err != nil {
			return err
		}
		want, ok := expected[parent]
		if ok && !directoryIdentityEqual(want, actual) {
			return txError("parent_changed", fmt.Sprintf("parent directory %q changed after validation", parent))
		}
	}
	return nil
}

func parentFingerprints(root string, rels []string) (map[string]plans.Fingerprint, error) {
	out := map[string]plans.Fingerprint{}
	rootFP, err := plans.Snapshot(root, false)
	if err != nil {
		return nil, err
	}
	out[""] = rootFP
	for _, rel := range rels {
		for _, parent := range ancestorDirs(rel) {
			if _, exists := out[parent]; exists {
				continue
			}
			name := root
			if parent != "" {
				name = pathOnRoot(root, parent)
			}
			info, err := os.Lstat(name)
			if errors.Is(err, os.ErrNotExist) {
				continue
			}
			if err != nil {
				return nil, err
			}
			if info.Mode()&os.ModeSymlink != 0 || !info.IsDir() {
				return nil, txError("invalid_parent", fmt.Sprintf("parent directory %q is not a real directory", parent))
			}
			fp, err := plans.Snapshot(name, false)
			if err != nil {
				return nil, err
			}
			out[parent] = fp
		}
	}
	return out, nil
}

func syncDir(name string) error {
	dir, err := os.Open(name)
	if err != nil {
		return err
	}
	defer dir.Close()
	return dir.Sync()
}

func ensureDirectory(name string, mode os.FileMode, device uint64) error {
	info, err := os.Lstat(name)
	if errors.Is(err, os.ErrNotExist) {
		if err := os.Mkdir(name, mode); err != nil {
			return err
		}
		if err := syncDir(filepath.Dir(name)); err != nil {
			return err
		}
		info, err = os.Lstat(name)
	}
	if err != nil {
		return err
	}
	if info.Mode()&os.ModeSymlink != 0 || !info.IsDir() {
		return txError("invalid_transaction_storage", fmt.Sprintf("transaction storage path %q is not a real directory", name))
	}
	fp, err := plans.Snapshot(name, false)
	if err != nil {
		return err
	}
	if device != 0 && fp.Device != device {
		return txError("cross_volume", fmt.Sprintf("transaction storage path %q is on another volume", name))
	}
	return nil
}

func waitBoundary(ctx context.Context) error {
	select {
	case <-ctx.Done():
		return ctx.Err()
	default:
		return nil
	}
}

func progress(sink func(plans.Progress), stage string, completed, total int, message string) {
	if sink != nil {
		sink(plans.Progress{Stage: stage, Completed: completed, Total: total, Message: message})
	}
}

func nowUTC() time.Time { return time.Now().UTC() }
