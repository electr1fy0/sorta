package transactions

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"testing"
	"time"

	"github.com/electr1fy0/sorta/internal/plans"
)

func TestRecoverRemovesRedundantDestinationFromInterruptedLinkFallback(t *testing.T) {
	root := t.TempDir()
	writeFixture(t, root, "source.txt", "link fallback content")
	config := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", config)
	t.Setenv("HOME", config)
	command := exec.Command(os.Args[0], "-test.run=^TestCrashHelper$")
	command.Env = append(os.Environ(), "SORTA_TEST_CRASH_POINT=before_place_move", "SORTA_TEST_CRASH_ROOT="+root)
	err := command.Run()
	exit, ok := err.(*exec.ExitError)
	if !ok || exit.ExitCode() != 73 {
		t.Fatalf("helper did not stop at the placement intent: %v", err)
	}

	store := New("")
	records, err := store.History(context.Background(), root)
	if err != nil || len(records) != 1 || records[0].Status != StatusPlacing {
		t.Fatalf("expected one interrupted placing transaction, got %+v (%v)", records, err)
	}
	stage := filepath.Join(root, ".sorta", "transactions", records[0].ID, "staging", "move-000000")
	destination := filepath.Join(root, "destination.txt")
	if err := os.Link(stage, destination); err != nil {
		t.Fatalf("simulate crash between fallback link and unlink: %v", err)
	}

	recovered, err := store.Recover(context.Background(), root, nil)
	if err != nil {
		t.Fatalf("Recover() error = %v", err)
	}
	if len(recovered) != 1 || recovered[0].Status != StatusRecovered {
		t.Fatalf("Recover() = %+v", recovered)
	}
	if got := readFixture(t, root, "source.txt"); got != "link fallback content" {
		t.Fatalf("restored source = %q", got)
	}
	if _, err := os.Lstat(destination); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("rollback left a duplicate destination link: err=%v", err)
	}
}

func TestHistoryRejectsManifestOperationCountMismatchWithoutPanicking(t *testing.T) {
	root := t.TempDir()
	rootFingerprint, err := plans.Snapshot(root, false)
	if err != nil {
		t.Fatal(err)
	}
	id := "badmanifest"
	dir := filepath.Join(root, ".sorta", "transactions", id)
	if err := os.MkdirAll(dir, 0700); err != nil {
		t.Fatal(err)
	}
	manifest := journalManifest{
		Version:            journalVersion,
		Root:               root,
		RootFingerprint:    rootFingerprint,
		PlanID:             "plan",
		SelectionDigest:    "digest",
		Record:             Record{ID: id, Root: root, Status: StatusPrepared, CreatedAt: time.Now().UTC(), Operations: []plans.Operation{}},
		Operations:         []journalOperation{{Operation: plans.Operation{ID: "op1", Kind: plans.KindMove, Source: "source.txt", Destination: "destination.txt"}, StagePath: ".sorta/transactions/" + id + "/staging/move-000000", MoveStatus: "pending"}},
		ParentFingerprints: map[string]plans.Fingerprint{"": rootFingerprint},
	}
	data, err := json.Marshal(manifest)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "journal.json"), data, 0600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "events.ndjson"), nil, 0600); err != nil {
		t.Fatal(err)
	}

	if _, err := New("").History(context.Background(), root); err == nil {
		t.Fatal("History accepted a manifest with inconsistent operation counts")
	} else {
		requireCode(t, err, "malformed_journal")
	}
}
