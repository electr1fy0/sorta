package transactions

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/electr1fy0/sorta/internal/plans"
)

// BenchmarkApply1000Moves measures the durable transaction path on a
// representative flat folder. Fixture creation and planning stay outside the
// timed section so the result reflects validation, journaling, and moves.
func BenchmarkApply1000Moves(b *testing.B) {
	config := b.TempDir()
	b.Setenv("HOME", config)
	b.Setenv("XDG_CONFIG_HOME", config)

	for iteration := 0; iteration < b.N; iteration++ {
		b.StopTimer()
		root := filepath.Join(b.TempDir(), "root")
		if err := os.Mkdir(root, 0755); err != nil {
			b.Fatal(err)
		}
		if err := os.Mkdir(filepath.Join(root, "destination"), 0755); err != nil {
			b.Fatal(err)
		}
		rootFP, err := plans.Snapshot(root, false)
		if err != nil {
			b.Fatal(err)
		}
		p := plans.Plan{
			ID:              fmt.Sprintf("benchmark-%d", iteration),
			Root:            root,
			Mode:            "rules",
			RootFingerprint: rootFP,
			CreatedAt:       time.Now().UTC(),
			Operations:      make([]plans.Operation, 1000),
		}
		selected := make([]string, 1000)
		for i := 0; i < 1000; i++ {
			name := fmt.Sprintf("source-%04d.txt", i)
			if err := os.WriteFile(filepath.Join(root, name), []byte("representative fixture contents\n"), 0644); err != nil {
				b.Fatal(err)
			}
			fp, err := plans.Snapshot(filepath.Join(root, name), false)
			if err != nil {
				b.Fatal(err)
			}
			id := fmt.Sprintf("move-%04d", i)
			p.Operations[i] = plans.Operation{
				ID:          id,
				Kind:        plans.KindMove,
				Source:      name,
				Destination: fmt.Sprintf("destination/%s", name),
				Size:        fp.Size,
				Fingerprint: fp,
			}
			selected[i] = id
		}
		b.StartTimer()
		if _, err := New(config).Apply(context.Background(), p, selected, "", nil); err != nil {
			b.Fatal(err)
		}
	}
}
