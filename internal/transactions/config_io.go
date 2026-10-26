package transactions

import (
	"context"
	"os"
	"strings"

	"github.com/electr1fy0/sorta/internal/plans"
)

const maxRelativeConfigBytes = 1 << 20

// ReadRelativeFile reads one root-relative regular file without following a
// symbolic link in its path. The caller chooses the maximum accepted size.
// A missing file or parent is reported as os.ErrNotExist.
func ReadRelativeFile(ctx context.Context, root, rel string, limit int64) ([]byte, os.FileMode, error) {
	if err := validateConfigIOPath(rel); err != nil {
		return nil, 0, err
	}
	if limit <= 0 {
		return nil, 0, txError("invalid_limit", "relative file read limit must be greater than zero")
	}
	if err := waitBoundary(ctx); err != nil {
		return nil, 0, err
	}
	return readRelativeConfigFile(ctx, root, rel, limit)
}

// WriteRelativeFile atomically replaces one root-relative regular file. It
// creates missing parent directories without following links and calls check
// with the current bytes and existence before writing and again immediately
// before replacement. Callers supply the revision policy in check.
func WriteRelativeFile(ctx context.Context, root, rel string, data []byte, mode os.FileMode, check func(current []byte, exists bool) error) error {
	if err := validateConfigIOPath(rel); err != nil {
		return err
	}
	if len(data) > maxRelativeConfigBytes {
		return txError("config_too_large", "relative config file exceeds the 1 MiB limit")
	}
	if err := waitBoundary(ctx); err != nil {
		return err
	}
	if mode.Perm() == 0 {
		mode = 0644
	}
	return writeRelativeConfigFile(ctx, root, rel, data, mode.Perm(), check)
}

func validateConfigIOPath(rel string) error {
	if err := plans.ValidateRelative(rel); err != nil {
		return err
	}
	parts := strings.Split(rel, "/")
	if len(parts) > 1 && strings.EqualFold(parts[0], ".sorta") && (strings.EqualFold(parts[1], "transactions") || strings.EqualFold(parts[1], "legacy-transactions") || strings.EqualFold(parts[1], "holding")) {
		return txError("reserved_path", "transaction journals and reversible holding paths are reserved")
	}
	return nil
}
