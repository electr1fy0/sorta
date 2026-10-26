package transactions

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/electr1fy0/sorta/internal/plans"
)

func testStore(t *testing.T) *Store {
	t.Helper()
	config := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", config)
	t.Setenv("HOME", config)
	return New(filepath.Join(config, "custom-store"))
}

func writeFixture(t *testing.T, root, rel, contents string) {
	t.Helper()
	name := filepath.Join(root, filepath.FromSlash(rel))
	if err := os.MkdirAll(filepath.Dir(name), 0755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(name, []byte(contents), 0644); err != nil {
		t.Fatal(err)
	}
}

func movePlan(t *testing.T, root, id, source, destination string) plans.Plan {
	t.Helper()
	rootFP, err := plans.Snapshot(root, false)
	if err != nil {
		t.Fatal(err)
	}
	fp, err := plans.Snapshot(filepath.Join(root, filepath.FromSlash(source)), false)
	if err != nil {
		t.Fatal(err)
	}
	return plans.Plan{
		ID:              id,
		Root:            root,
		Mode:            "rules",
		RootFingerprint: rootFP,
		CreatedAt:       time.Now().UTC(),
		Operations: []plans.Operation{{
			ID:          "op1",
			Kind:        plans.KindMove,
			Source:      source,
			Destination: destination,
			Size:        fp.Size,
			Fingerprint: fp,
			Reason:      "test move",
		}},
	}
}

func selectedIDs(p plans.Plan) []string {
	ids := make([]string, len(p.Operations))
	for i, op := range p.Operations {
		ids[i] = op.ID
	}
	return ids
}

func readFixture(t *testing.T, root, rel string) string {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(root, filepath.FromSlash(rel)))
	if err != nil {
		t.Fatal(err)
	}
	return string(data)
}

func requireCode(t *testing.T, err error, code string) {
	t.Helper()
	if err == nil {
		t.Fatalf("expected error code %q, got nil", code)
	}
	var planErr *plans.Error
	if !errors.As(err, &planErr) {
		t.Fatalf("expected plans.Error %q, got %T: %v", code, err, err)
	}
	if planErr.Code != code {
		t.Fatalf("error code = %q, want %q: %v", planErr.Code, code, err)
	}
}

func TestValidateIsReadOnlyAndApplyUndoCycle(t *testing.T) {
	root := t.TempDir()
	writeFixture(t, root, "a.txt", "alpha")
	writeFixture(t, root, "b.txt", "beta")
	rootFP, _ := plans.Snapshot(root, false)
	a, _ := plans.Snapshot(filepath.Join(root, "a.txt"), false)
	b, _ := plans.Snapshot(filepath.Join(root, "b.txt"), false)
	p := plans.Plan{
		ID: "cycle-plan", Root: root, Mode: "rename", RootFingerprint: rootFP,
		CreatedAt: time.Now().UTC(),
		Operations: []plans.Operation{
			{ID: "a-to-b", Kind: "rename", Source: "a.txt", Destination: "b.txt", Size: a.Size, Fingerprint: a, GroupID: "cycle"},
			{ID: "b-to-a", Kind: "rename", Source: "b.txt", Destination: "a.txt", Size: b.Size, Fingerprint: b, GroupID: "cycle"},
		},
	}
	store := testStore(t)
	if _, err := store.Validate(context.Background(), p, []string{"a-to-b"}); err == nil {
		t.Fatal("partial rename cycle should be rejected")
	} else {
		requireCode(t, err, "dependency_required")
	}
	if _, err := os.Stat(filepath.Join(root, ".sorta")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("Validate created .sorta: %v", err)
	}
	if _, err := store.Validate(context.Background(), p, selectedIDs(p)); err != nil {
		t.Fatalf("complete cycle validation: %v", err)
	}
	record, err := store.Apply(context.Background(), p, selectedIDs(p), "cycle-request", nil)
	if err != nil {
		t.Fatalf("Apply cycle: %v", err)
	}
	if record.Status != StatusCommitted {
		t.Fatalf("status = %q", record.Status)
	}
	if got := readFixture(t, root, "a.txt"); got != "beta" {
		t.Fatalf("a.txt = %q", got)
	}
	if got := readFixture(t, root, "b.txt"); got != "alpha" {
		t.Fatalf("b.txt = %q", got)
	}
	again, err := store.Apply(context.Background(), p, selectedIDs(p), "cycle-request", nil)
	if err != nil || again.ID != record.ID {
		t.Fatalf("idempotent Apply = (%+v, %v)", again, err)
	}
	history, err := store.History(context.Background(), root)
	if err != nil || len(history) != 1 || history[0].ID != record.ID {
		t.Fatalf("History = %+v, %v", history, err)
	}
	undo, err := store.UndoPlan(context.Background(), root, record.ID)
	if err != nil {
		t.Fatalf("UndoPlan: %v", err)
	}
	undone, err := store.Apply(context.Background(), undo, selectedIDs(undo), "undo-cycle-request", nil)
	if err != nil {
		t.Fatalf("Apply undo: %v", err)
	}
	if undone.UndoOf != record.ID || undone.Status != StatusCommitted {
		t.Fatalf("undo record = %+v", undone)
	}
	if got := readFixture(t, root, "a.txt"); got != "alpha" {
		t.Fatalf("restored a.txt = %q", got)
	}
	if got := readFixture(t, root, "b.txt"); got != "beta" {
		t.Fatalf("restored b.txt = %q", got)
	}
	if _, err := store.UndoPlan(context.Background(), root, record.ID); err == nil {
		t.Fatal("expected already-undone error")
	} else {
		requireCode(t, err, "already_undone")
	}
}

func TestApplyBlocksUncleanLegacyTransactionsWithRecoveryPath(t *testing.T) {
	root := t.TempDir()
	writeFixture(t, root, "source.txt", "original")
	writeFixture(t, root, ".sorta/legacy-transactions/legacy-job/staged/source.txt", "original")
	store := testStore(t)
	p := movePlan(t, root, "legacy-block-plan", "source.txt", "destination.txt")
	_, err := store.Apply(context.Background(), p, selectedIDs(p), "", nil)
	requireCode(t, err, "legacy_recovery_required")
	var planErr *plans.Error
	if !errors.As(err, &planErr) || !strings.Contains(planErr.RecoveryAction, "legacy-job") {
		t.Fatalf("legacy recovery action does not identify the staged path: %v", err)
	}
	if got := readFixture(t, root, "source.txt"); got != "original" {
		t.Fatalf("source changed while legacy data blocked Apply: %q", got)
	}
	if _, err := store.Inspect(context.Background(), root); err == nil {
		t.Fatal("Inspect should surface the unclean legacy transaction")
	} else {
		requireCode(t, err, "legacy_recovery_required")
	}
	if _, err := store.Recover(context.Background(), root, nil); err == nil {
		t.Fatal("Recover should not report clean recovery while legacy data remains")
	} else {
		requireCode(t, err, "legacy_recovery_required")
	}
}

func TestOldLegacyTransactionDirectorySurfacesManualRecovery(t *testing.T) {
	root := t.TempDir()
	legacy := filepath.Join(root, ".sorta", "transactions", "20241010T080000.000000000Z")
	if err := os.MkdirAll(filepath.Join(legacy, "staged"), 0755); err != nil {
		t.Fatal(err)
	}
	store := testStore(t)
	_, err := store.History(context.Background(), root)
	requireCode(t, err, "legacy_recovery_required")
	var planErr *plans.Error
	if !errors.As(err, &planErr) || !strings.Contains(planErr.RecoveryAction, legacy) {
		t.Fatalf("manual recovery action does not identify the legacy directory: %v", err)
	}
}

func TestEmptyPreManifestTransactionDirectoryIsIgnored(t *testing.T) {
	root := t.TempDir()
	if err := os.MkdirAll(filepath.Join(root, ".sorta", "transactions", "0123456789abcdef0123456789abcdef"), 0700); err != nil {
		t.Fatal(err)
	}
	history, err := testStore(t).History(context.Background(), root)
	if err != nil || len(history) != 0 {
		t.Fatalf("History for empty crash orphan = (%+v, %v)", history, err)
	}
}

func TestJournalDecoderRejectsDuplicateKeysAtEveryDepth(t *testing.T) {
	for _, raw := range []string{
		`{"version":1,"version":2}`,
		`{"event":{"sequence":1,"sequence":2}}`,
		`{"items":[{"id":"one","id":"two"}]}`,
	} {
		var value map[string]any
		if err := decodeStrictJSON([]byte(raw), &value); err == nil {
			t.Fatalf("decodeStrictJSON accepted duplicate key in %s", raw)
		}
	}
}

func TestJournalReplayRejectsMutableOperationPathAndInvalidState(t *testing.T) {
	op := plans.Operation{ID: "move-one", Kind: plans.KindMove, Source: "source.txt", Destination: "destination.txt"}
	j := &journal{State: StatusStaging, Operations: []journalOperation{{Operation: op}}}
	changed := op
	changed.Destination = "other.txt"
	event := journalEvent{
		Version:  journalVersion,
		Sequence: 1,
		Operations: []indexedJournalOperation{{
			Index:     0,
			Operation: journalOperation{Operation: changed, MoveStatus: "staged"},
		}},
	}
	data, err := json.Marshal(event)
	if err != nil {
		t.Fatal(err)
	}
	if err := replayJournalEvents(append(data, '\n'), j); err == nil {
		t.Fatal("journal replay accepted a changed destination path")
	}

	badState := journalEvent{Version: journalVersion, Sequence: 1, State: &journalState{State: StatusCommitted, RecordStatus: StatusRollingBack}}
	data, err = json.Marshal(badState)
	if err != nil {
		t.Fatal(err)
	}
	j = &journal{State: StatusPrepared}
	if err := replayJournalEvents(append(data, '\n'), j); err == nil {
		t.Fatal("journal replay accepted mismatched state and record status")
	}
}

func TestDestinationUnicodeAliasesAreRejected(t *testing.T) {
	root := t.TempDir()
	writeFixture(t, root, "one.txt", "one")
	writeFixture(t, root, "two.txt", "two")
	rootFP, _ := plans.Snapshot(root, false)
	one, _ := plans.Snapshot(filepath.Join(root, "one.txt"), false)
	two, _ := plans.Snapshot(filepath.Join(root, "two.txt"), false)
	p := plans.Plan{
		ID: "unicode-aliases", Root: root, Mode: "rename", RootFingerprint: rootFP,
		Operations: []plans.Operation{
			{ID: "one", Kind: "rename", Source: "one.txt", Destination: "Café.txt", Fingerprint: one, Size: one.Size},
			{ID: "two", Kind: "rename", Source: "two.txt", Destination: "Cafe\u0301.txt", Fingerprint: two, Size: two.Size},
		},
	}
	_, err := New("").Validate(context.Background(), p, selectedIDs(p))
	requireCode(t, err, "destination_conflict")
}

func TestCaseOnlyRenameAliasValidatesOnCaseInsensitiveVolume(t *testing.T) {
	root := t.TempDir()
	writeFixture(t, root, "Name.txt", "contents")
	alt := filepath.Join(root, "name.txt")
	info, err := os.Lstat(alt)
	if errors.Is(err, os.ErrNotExist) {
		t.Skip("temporary volume is case-sensitive")
	}
	if err != nil {
		t.Fatal(err)
	}
	if info.Mode()&os.ModeSymlink != 0 {
		t.Skip("alternate-case lookup resolved to an unexpected symlink")
	}
	p := movePlan(t, root, "case-only-rename", "Name.txt", "name.txt")
	p.Operations[0].Kind = "rename"
	if _, err := New("").Validate(context.Background(), p, selectedIDs(p)); err != nil {
		t.Fatalf("case-only rename should validate when destination resolves to source: %v", err)
	}
}

func TestUndoPlanReportsDestinationConflictBeforeApply(t *testing.T) {
	root := t.TempDir()
	writeFixture(t, root, "source.txt", "original")
	store := testStore(t)
	p := movePlan(t, root, "move-plan", "source.txt", "moved.txt")
	record, err := store.Apply(context.Background(), p, selectedIDs(p), "move-key", nil)
	if err != nil {
		t.Fatal(err)
	}
	writeFixture(t, root, "source.txt", "new user file")
	if _, err := store.UndoPlan(context.Background(), root, record.ID); err == nil {
		t.Fatal("UndoPlan should expose the occupied restore path")
	} else {
		requireCode(t, err, "destination_conflict")
	}
	if got := readFixture(t, root, "source.txt"); got != "new user file" {
		t.Fatalf("occupied path changed: %q", got)
	}
	if got := readFixture(t, root, "moved.txt"); got != "original" {
		t.Fatalf("moved file changed: %q", got)
	}
}

func TestDestinationConflictNeverOverwrites(t *testing.T) {
	root := t.TempDir()
	writeFixture(t, root, "source.txt", "source")
	store := testStore(t)
	p := movePlan(t, root, "conflict-plan", "source.txt", "destination.txt")
	if _, err := store.Validate(context.Background(), p, selectedIDs(p)); err != nil {
		t.Fatal(err)
	}
	writeFixture(t, root, "destination.txt", "unrelated")
	record, err := store.Apply(context.Background(), p, selectedIDs(p), "conflict-key", nil)
	if err == nil {
		t.Fatal("Apply should reject an occupied destination")
	}
	requireCode(t, err, "destination_conflict")
	if record.ID != "" && record.Status != StatusRolledBack {
		t.Fatalf("unexpected conflict record: %+v", record)
	}
	if got := readFixture(t, root, "source.txt"); got != "source" {
		t.Fatalf("source changed: %q", got)
	}
	if got := readFixture(t, root, "destination.txt"); got != "unrelated" {
		t.Fatalf("destination overwritten: %q", got)
	}
}

func TestSymlinkedParentIsRejectedWithoutTouchingTarget(t *testing.T) {
	root := t.TempDir()
	outside := t.TempDir()
	writeFixture(t, root, "nested/source.txt", "inside")
	writeFixture(t, outside, "source.txt", "outside")
	store := testStore(t)
	p := movePlan(t, root, "symlink-plan", "nested/source.txt", "out/destination.txt")
	if _, err := store.Validate(context.Background(), p, selectedIDs(p)); err == nil {
		t.Fatal("missing destination parent should be rejected")
	} else {
		requireCode(t, err, "missing_parent")
	}
	if err := os.Mkdir(filepath.Join(root, "out"), 0755); err != nil {
		t.Fatal(err)
	}
	if _, err := store.Validate(context.Background(), p, selectedIDs(p)); err != nil {
		t.Fatal(err)
	}
	if err := os.Rename(filepath.Join(root, "nested"), filepath.Join(root, "nested-original")); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(outside, filepath.Join(root, "nested")); err != nil {
		t.Fatal(err)
	}
	if _, err := store.Apply(context.Background(), p, selectedIDs(p), "symlink-key", nil); err == nil {
		t.Fatal("Apply followed a substituted symlink parent")
	}
	if got := readFixture(t, outside, "source.txt"); got != "outside" {
		t.Fatalf("outside file changed: %q", got)
	}
	if got := readFixture(t, root, "nested-original/source.txt"); got != "inside" {
		t.Fatalf("original file changed: %q", got)
	}
}

func TestDedupeVerifiesKeeperAndMovesToUndoableHolding(t *testing.T) {
	root := t.TempDir()
	writeFixture(t, root, "keeper.txt", "same-content")
	writeFixture(t, root, "duplicate.txt", "same-content")
	rootFP, _ := plans.Snapshot(root, false)
	keeper, _ := plans.Snapshot(filepath.Join(root, "keeper.txt"), true)
	duplicate, _ := plans.Snapshot(filepath.Join(root, "duplicate.txt"), true)
	p := plans.Plan{
		ID: "dedupe-plan", Root: root, Mode: "duplicates", RootFingerprint: rootFP,
		CreatedAt: time.Now().UTC(),
		Operations: []plans.Operation{
			{ID: "hold-root", Kind: plans.KindMkdir, Destination: ".sorta/holding"},
			{ID: "hold-plan", Kind: plans.KindMkdir, Destination: ".sorta/holding/dedupe-plan", DependsOn: []string{"hold-root"}},
			{ID: "dedupe", Kind: "dedupe", Source: "duplicate.txt", Destination: ".sorta/holding/dedupe-plan/duplicate.txt", Size: duplicate.Size, Fingerprint: duplicate, GroupID: "dups", DependsOn: []string{"hold-plan"}},
		},
		DuplicateGroups: []plans.DuplicateGroup{{
			ID: "dups", Keeper: "keeper.txt", Members: []string{"keeper.txt", "duplicate.txt"},
			Fingerprints: map[string]plans.Fingerprint{"keeper.txt": keeper, "duplicate.txt": duplicate}, Size: duplicate.Size,
		}},
	}
	store := testStore(t)
	record, err := store.Apply(context.Background(), p, selectedIDs(p), "dedupe-key", nil)
	if err != nil {
		t.Fatalf("dedupe Apply: %v", err)
	}
	if got := readFixture(t, root, ".sorta/holding/dedupe-plan/duplicate.txt"); got != "same-content" {
		t.Fatalf("held duplicate = %q", got)
	}
	if got := readFixture(t, root, "keeper.txt"); got != "same-content" {
		t.Fatalf("keeper = %q", got)
	}
	undo, err := store.UndoPlan(context.Background(), root, record.ID)
	if err != nil {
		t.Fatalf("dedupe UndoPlan: %v", err)
	}
	if _, err := store.Apply(context.Background(), undo, selectedIDs(undo), "dedupe-undo-key", nil); err != nil {
		t.Fatalf("dedupe ApplyUndo: %v", err)
	}
	if got := readFixture(t, root, "duplicate.txt"); got != "same-content" {
		t.Fatalf("restored duplicate = %q", got)
	}
	if _, err := os.Stat(filepath.Join(root, ".sorta", "holding", "dedupe-plan")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("explicit holding directory was not removed by undo: %v", err)
	}
}

func TestDedupeRejectsChangedKeeper(t *testing.T) {
	root := t.TempDir()
	writeFixture(t, root, "keeper.txt", "same-content")
	writeFixture(t, root, "duplicate.txt", "same-content")
	rootFP, _ := plans.Snapshot(root, false)
	keeper, _ := plans.Snapshot(filepath.Join(root, "keeper.txt"), true)
	duplicate, _ := plans.Snapshot(filepath.Join(root, "duplicate.txt"), true)
	p := plans.Plan{
		ID: "dedupe-stale", Root: root, Mode: "duplicates", RootFingerprint: rootFP,
		Operations:      []plans.Operation{{ID: "d", Kind: "dedupe", Source: "duplicate.txt", Destination: ".sorta/holding/duplicate.txt", Fingerprint: duplicate, GroupID: "g"}},
		DuplicateGroups: []plans.DuplicateGroup{{ID: "g", Keeper: "keeper.txt", Members: []string{"keeper.txt", "duplicate.txt"}, Fingerprints: map[string]plans.Fingerprint{"keeper.txt": keeper, "duplicate.txt": duplicate}}},
	}
	writeFixture(t, root, "keeper.txt", "changed-content")
	if _, err := testStore(t).Validate(context.Background(), p, selectedIDs(p)); err == nil {
		t.Fatal("changed keeper should make plan stale")
	} else {
		requireCode(t, err, "stale_plan")
	}
}

func TestCancelledAndInjectedFailureRollBack(t *testing.T) {
	root := t.TempDir()
	writeFixture(t, root, "source.txt", "contents")
	store := testStore(t)
	p := movePlan(t, root, "rollback-plan", "source.txt", "destination.txt")
	store.fault = func(point string) error {
		if point == "after_stage_move" {
			return errors.New("injected failure")
		}
		return nil
	}
	record, err := store.Apply(context.Background(), p, selectedIDs(p), "fault-key", nil)
	if err == nil {
		t.Fatal("expected injected failure")
	}
	if record.Status != StatusRolledBack {
		t.Fatalf("record status = %q, want rolled_back (err %v)", record.Status, err)
	}
	if got := readFixture(t, root, "source.txt"); got != "contents" {
		t.Fatalf("source not restored: %q", got)
	}
	if _, err := os.Stat(filepath.Join(root, "destination.txt")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("destination unexpectedly exists: %v", err)
	}

	root2 := t.TempDir()
	writeFixture(t, root2, "source.txt", "contents")
	store2 := testStore(t)
	p2 := movePlan(t, root2, "cancel-plan", "source.txt", "destination.txt")
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	if _, err := store2.Apply(ctx, p2, selectedIDs(p2), "cancel-key", nil); !errors.Is(err, context.Canceled) {
		t.Fatalf("cancelled Apply error = %v", err)
	}
	if got := readFixture(t, root2, "source.txt"); got != "contents" {
		t.Fatalf("cancelled Apply changed source: %q", got)
	}
}

func TestRollbackConflictPreservesRecoveryCopy(t *testing.T) {
	root := t.TempDir()
	writeFixture(t, root, "source.txt", "original copy")
	store := testStore(t)
	p := movePlan(t, root, "blocked-rollback", "source.txt", "destination.txt")
	store.fault = func(point string) error {
		switch point {
		case "after_place_move":
			writeFixture(t, root, "source.txt", "new unrelated file")
			return errors.New("trigger rollback after placement")
		case "before_restore_source":
			return errors.New("injected rollback I/O failure")
		}
		return nil
	}
	record, err := store.Apply(context.Background(), p, selectedIDs(p), "blocked-rollback-key", nil)
	if err == nil {
		t.Fatal("expected rollback conflict")
	}
	if record.Status != StatusNeedsAttention {
		t.Fatalf("record status = %q, want needs_attention (err %v)", record.Status, err)
	}
	if got := readFixture(t, root, "source.txt"); got != "new unrelated file" {
		t.Fatalf("unrelated file was overwritten: %q", got)
	}
	stageRel := filepath.Join(".sorta", "transactions", record.ID, "staging", "move-000000")
	if got := readFixture(t, root, filepath.ToSlash(stageRel)); got != "original copy" {
		t.Fatalf("recoverable staging copy was lost: %q", got)
	}
	store.fault = nil
	if err := os.Remove(filepath.Join(root, "source.txt")); err != nil {
		t.Fatal(err)
	}
	recovered, err := store.Recover(context.Background(), root, nil)
	if err != nil {
		t.Fatal(err)
	}
	if len(recovered) != 1 || recovered[0].Status != StatusRecovered {
		t.Fatalf("Recover = %+v", recovered)
	}
	if got := readFixture(t, root, "source.txt"); got != "original copy" {
		t.Fatalf("source was not restored: %q", got)
	}
	if _, err := os.Stat(filepath.Join(root, "destination.txt")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("destination was not cleared: %v", err)
	}
}

func TestMutationLockIsGlobalAcrossStoreRootsAndHonorsCancellation(t *testing.T) {
	first := New(filepath.Join(t.TempDir(), "first"))
	second := New(filepath.Join(t.TempDir(), "second"))
	entered := make(chan struct{})
	release := make(chan struct{})
	done := make(chan error, 1)
	go func() {
		done <- first.WithMutationLock(context.Background(), func() error {
			close(entered)
			<-release
			return nil
		})
	}()
	<-entered
	ctx, cancel := context.WithTimeout(context.Background(), 40*time.Millisecond)
	defer cancel()
	err := second.WithMutationLock(ctx, func() error { return nil })
	if !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("second global lock error = %v", err)
	}
	close(release)
	if err := <-done; err != nil {
		t.Fatal(err)
	}
}

func TestMalformedJournalIsRejected(t *testing.T) {
	root := t.TempDir()
	txDir := filepath.Join(root, ".sorta", "transactions", "invalid")
	if err := os.MkdirAll(txDir, 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(txDir, "journal.json"), []byte("{not json"), 0600); err != nil {
		t.Fatal(err)
	}
	if _, err := testStore(t).History(context.Background(), root); err == nil {
		t.Fatal("malformed journal should be rejected")
	} else {
		requireCode(t, err, "malformed_journal")
	}
}

func TestCrashHelper(t *testing.T) {
	target := os.Getenv("SORTA_TEST_CRASH_POINT")
	if target == "" {
		return
	}
	root := os.Getenv("SORTA_TEST_CRASH_ROOT")
	p := movePlan(t, root, "crash-plan", "source.txt", "destination.txt")
	store := New("")
	store.fault = func(point string) error {
		if point == target {
			os.Exit(73)
		}
		return nil
	}
	_, _ = store.Apply(context.Background(), p, selectedIDs(p), "crash-idempotency", nil)
	os.Exit(74)
}

func TestProcessCrashRecoveryAtMutationBoundaries(t *testing.T) {
	points := []string{"before_stage_move", "after_stage_move", "after_place_move", "before_commit", "after_commit"}
	for _, point := range points {
		t.Run(point, func(t *testing.T) {
			root := t.TempDir()
			writeFixture(t, root, "source.txt", "crash-content")
			config := t.TempDir()
			t.Setenv("XDG_CONFIG_HOME", config)
			t.Setenv("HOME", config)
			cmd := exec.Command(os.Args[0], "-test.run=^TestCrashHelper$")
			cmd.Env = append(os.Environ(), "SORTA_TEST_CRASH_POINT="+point, "SORTA_TEST_CRASH_ROOT="+root)
			err := cmd.Run()
			exit, ok := err.(*exec.ExitError)
			if !ok || exit.ExitCode() != 73 {
				t.Fatalf("helper did not stop at %q: %v", point, err)
			}
			store := New("")
			recovered, err := store.Recover(context.Background(), root, nil)
			if err != nil {
				t.Fatalf("Recover: %v", err)
			}
			if point == "after_commit" {
				if len(recovered) != 0 {
					t.Fatalf("committed transaction was recovered: %+v", recovered)
				}
				if got := readFixture(t, root, "destination.txt"); got != "crash-content" {
					t.Fatalf("committed destination = %q", got)
				}
				history, err := store.History(context.Background(), root)
				if err != nil || len(history) != 1 || history[0].Status != StatusCommitted {
					t.Fatalf("committed History = %+v, %v", history, err)
				}
				return
			}
			if len(recovered) != 1 || recovered[0].Status != StatusRecovered {
				t.Fatalf("recovery result = %+v", recovered)
			}
			if got := readFixture(t, root, "source.txt"); got != "crash-content" {
				t.Fatalf("recovered source = %q", got)
			}
			if _, err := os.Stat(filepath.Join(root, "destination.txt")); !errors.Is(err, os.ErrNotExist) {
				t.Fatalf("recovered destination still exists: %v", err)
			}
		})
	}
}

func TestUndoIsLatestFirst(t *testing.T) {
	root := t.TempDir()
	writeFixture(t, root, "a", "A")
	writeFixture(t, root, "b", "B")
	store := testStore(t)
	p1 := movePlan(t, root, "plan1", "a", "moved-a")
	first, err := store.Apply(context.Background(), p1, selectedIDs(p1), "key1", nil)
	if err != nil {
		t.Fatal(err)
	}
	p2 := movePlan(t, root, "plan2", "b", "moved-b")
	second, err := store.Apply(context.Background(), p2, selectedIDs(p2), "key2", nil)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := store.UndoPlan(context.Background(), root, first.ID); err == nil {
		t.Fatal("expected latest-first conflict")
	} else {
		requireCode(t, err, "not_latest_transaction")
	}
	undo, err := store.UndoPlan(context.Background(), root, second.ID)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := store.Apply(context.Background(), undo, selectedIDs(undo), "undo2", nil); err != nil {
		t.Fatal(err)
	}
	if _, err := store.UndoPlan(context.Background(), root, first.ID); err != nil {
		t.Fatalf("older transaction should become latest after newest undo: %v", err)
	}
}

func TestSelectedPlanPathsRejectEscapesAndPackages(t *testing.T) {
	root := t.TempDir()
	writeFixture(t, root, "source.txt", "data")
	store := testStore(t)
	p := movePlan(t, root, "unsafe-plan", "source.txt", "../escape.txt")
	_, err := store.Validate(context.Background(), p, selectedIDs(p))
	if err == nil {
		t.Fatal("expected escaping destination to fail")
	}
	if !strings.Contains(err.Error(), "escapes") {
		t.Fatalf("unexpected path error: %v", err)
	}
	writeFixture(t, root, "Nested.app/Contents/inside.txt", "package content")
	packagePlan := movePlan(t, root, "package-plan", "Nested.app/Contents/inside.txt", "safe/inside.txt")
	if _, err := store.Validate(context.Background(), packagePlan, selectedIDs(packagePlan)); err == nil {
		t.Fatal("package internals should be rejected")
	} else {
		requireCode(t, err, "opaque_package")
	}
	reservedPlan := movePlan(t, root, "reserved-plan", "source.txt", ".SORTA/transactions/forged/file.txt")
	if _, err := store.Validate(context.Background(), reservedPlan, selectedIDs(reservedPlan)); err == nil {
		t.Fatal("case-folded transaction storage path should be rejected")
	} else {
		requireCode(t, err, "reserved_path")
	}
}
