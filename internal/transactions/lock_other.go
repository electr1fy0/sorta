//go:build !darwin && !linux

package transactions

import (
	"context"
	"os"
)

// Other platforms retain the in-process gate. Durable cross-process locking
// is implemented for the macOS and Linux targets used by the engine.
func acquireFileLock(_ context.Context, dataDir string) (func(), error) {
	if err := os.MkdirAll(dataDir, 0700); err != nil {
		return nil, err
	}
	return func() {}, nil
}
