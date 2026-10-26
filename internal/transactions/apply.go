package transactions

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"

	"github.com/electr1fy0/sorta/internal/plans"
)

func (s *Store) Apply(ctx context.Context, p plans.Plan, selected []string, key string, sink func(plans.Progress)) (Record, error) {
	unlock, err := s.acquireMutation(ctx)
	if err != nil {
		return Record{}, err
	}
	defer unlock()
	root, rootFP, err := canonicalRoot(p.Root)
	if err != nil {
		return Record{}, err
	}
	if !rootIdentityEqual(p.RootFingerprint, rootFP) {
		return Record{}, txError("stale_plan", "selected root identity changed after planning")
	}
	requested, err := selectedOperations(p, selected)
	if err != nil {
		return Record{}, err
	}
	digest := digestSelection(requested)
	if key != "" {
		journals, err := readAllJournals(root)
		if err != nil {
			return Record{}, err
		}
		for _, existing := range journals {
			existing.fault = s.fault
			if existing.Record.RequestKey != key {
				continue
			}
			if existing.PlanID != p.ID || existing.SelectionDigest != digest {
				return cloneRecord(existing.Record), txError("idempotency_conflict", "request key was already used for a different plan or selection")
			}
			if isStateTerminal(existing.State) {
				if existing.State == StatusNeedsAttention {
					return cloneRecord(existing.Record), txError("recovery_required", "the earlier request needs recovery before it can be considered complete")
				}
				if existing.State != StatusCommitted {
					return cloneRecord(existing.Record), txError("previous_request_failed", "the earlier request was rolled back and was not replayed")
				}
				return cloneRecord(existing.Record), nil
			}
			if err := recoverJournal(existing, nil, true); err != nil {
				return cloneRecord(existing.Record), err
			}
			return cloneRecord(existing.Record), txError("previous_request_failed", "the earlier uncertain request was rolled back and was not replayed")
		}
	}
	existingJournals, err := readAllJournals(root)
	if err != nil {
		return Record{}, err
	}
	if err := checkLegacyTransactions(root); err != nil {
		return Record{}, err
	}
	for _, existing := range existingJournals {
		switch existing.State {
		case StatusCommitted, StatusRolledBack, StatusRecovered:
			continue
		default:
			return cloneRecord(existing.Record), txError("recovery_required", fmt.Sprintf("transaction %q must be recovered before another transaction can begin", existing.Record.ID))
		}
	}
	ops, err := validateSelection(ctx, root, p, selected)
	if err != nil {
		return Record{}, err
	}
	if len(ops) == 0 {
		return Record{}, txError("empty_selection", "select at least one operation to apply")
	}
	if p.UndoOf != "" {
		if len(ops) != len(p.Operations) {
			return Record{}, txError("incomplete_undo", "an undo plan must be applied as a complete selection")
		}
		if err := s.validateUndoLatest(root, p.UndoOf); err != nil {
			return Record{}, err
		}
	}
	transactionID, err := newID()
	if err != nil {
		return Record{}, err
	}
	if err := prepareStorage(root, rootFP, transactionID); err != nil {
		return Record{}, err
	}
	stageRel := filepath.ToSlash(filepath.Join(".sorta", "transactions", transactionID, "staging"))
	record := Record{
		ID:         transactionID,
		Root:       root,
		Status:     StatusPrepared,
		CreatedAt:  nowUTC(),
		Operations: cloneOperations(ops),
		UndoOf:     p.UndoOf,
		RequestKey: key,
		PlanID:     p.ID,
	}
	paths := make([]string, 0, len(ops)*2)
	jops := make([]journalOperation, 0, len(ops))
	moveIndex := 0
	for _, op := range ops {
		jop := journalOperation{Operation: op}
		switch op.Kind {
		case plans.KindMove, "rename", "dedupe":
			jop.StagePath = fmt.Sprintf("%s/move-%06d", stageRel, moveIndex)
			jop.MoveStatus = "pending"
			moveIndex++
			paths = append(paths, op.Source, op.Destination)
		case plans.KindMkdir:
			jop.DirectoryStatus = "pending"
			jop.DirectoryMode = uint32(0755)
			paths = append(paths, op.Destination)
		case "rmdir":
			jop.DirectoryStatus = "pending"
			if info, err := os.Stat(pathOnRoot(root, op.Destination)); err == nil {
				jop.DirectoryMode = uint32(info.Mode().Perm())
			}
			jop.DirectoryFingerprint = op.Fingerprint
			paths = append(paths, op.Destination)
		default:
			return Record{}, &plans.Error{Code: "unsupported_operation", Message: fmt.Sprintf("operation kind %q is unsupported", op.Kind), OperationID: op.ID}
		}
		jops = append(jops, jop)
	}
	parents, err := parentFingerprints(root, paths)
	if err != nil {
		return Record{}, err
	}
	j := &journal{
		Version:            journalVersion,
		Root:               root,
		RootFingerprint:    rootFP,
		PlanID:             p.ID,
		SelectionDigest:    digest,
		State:              StatusPrepared,
		Record:             record,
		Operations:         jops,
		ParentFingerprints: parents,
		fault:              s.fault,
	}
	parents, err = parentFingerprints(root, append(paths, stageRel))
	if err != nil {
		return Record{}, err
	}
	j.ParentFingerprints = parents
	if err := writeJournal(j); err != nil {
		return Record{}, err
	}
	stageFingerprint, err := secureMkdir(root, stageRel, 0700, j.ParentFingerprints)
	if err != nil {
		return cloneRecord(j.Record), err
	}
	setJournalParent(j, stageRel, stageFingerprint)
	j.State = StatusStaging
	j.Record.Status = StatusStaging
	moves := moveOperationIndexes(j)
	if err := writeJournal(j); err != nil {
		return cloneRecord(j.Record), err
	}
	for start := 0; start < len(moves); start += moveJournalBatchSize {
		end := min(start+moveJournalBatchSize, len(moves))
		batch := moves[start:end]
		for _, index := range batch {
			j.Operations[index].MoveStatus = "staging"
			markJournalOperation(j, index)
		}
		if err := writeJournal(j); err != nil {
			return cloneRecord(j.Record), err
		}
		for offset, index := range batch {
			completed := start + offset
			if err := waitBoundary(ctx); err != nil {
				return s.failApply(j, err, sink)
			}
			jo := &j.Operations[index]
			op := jo.Operation
			if err := verifyParent(root, op.Source, j.ParentFingerprints); err != nil {
				return s.failApply(j, withOperation(err, op.ID), sink)
			}
			if op.Kind == "dedupe" && p.Mode != "undo" {
				candidate, mode, err := secureSnapshotContext(ctx, root, op.Source, true, j.ParentFingerprints)
				if err != nil {
					return s.failApply(j, withOperation(err, op.ID), sink)
				}
				if !mode.IsRegular() {
					return s.failApply(j, &plans.Error{Code: "source_unavailable", Message: "duplicate candidate is no longer a regular file", OperationID: op.ID}, sink)
				}
				if err := validateDuplicateKeeper(ctx, root, p, ops, op, candidate, rootFP); err != nil {
					return s.failApply(j, withOperation(err, op.ID), sink)
				}
			}
			if err := verifyExpectedFileContext(ctx, root, op.Source, op.Fingerprint, j.ParentFingerprints); err != nil {
				return s.failApply(j, withOperation(err, op.ID), sink)
			}
			if exists, _, err := securePathExists(root, jo.StagePath, j.ParentFingerprints); err != nil {
				return s.failApply(j, err, sink)
			} else if exists {
				return s.failApply(j, txError("staging_conflict", "transaction staging path is unexpectedly occupied"), sink)
			}
			if err := hitFailpoint(j, "before_stage_move"); err != nil {
				return s.failApply(j, err, sink)
			}
			if err := secureRename(root, op.Source, jo.StagePath, j.ParentFingerprints, op.Fingerprint); err != nil {
				return s.failApply(j, withOperation(txErrorCause("stage_failed", fmt.Sprintf("could not stage %q", op.Source), err), op.ID), sink)
			}
			if err := hitFailpoint(j, "after_stage_move"); err != nil {
				return s.failApply(j, err, sink)
			}
			if err := verifyExpectedFileContext(ctx, root, jo.StagePath, op.Fingerprint, j.ParentFingerprints); err != nil {
				return s.failApply(j, withOperation(err, op.ID), sink)
			}
			jo.MoveStatus = "staged"
			progress(sink, "staging", completed+1, len(moves), op.Source)
			markJournalOperation(j, index)
		}
		if err := syncMoveParents(j, batch, false); err != nil {
			return s.failApply(j, err, sink)
		}
		if err := writeJournal(j); err != nil {
			return s.failApply(j, err, sink)
		}
	}

	directories := sortDirectoriesByDepth(journalOperations(j), plans.KindMkdir, false)
	for completed, op := range directories {
		if err := waitBoundary(ctx); err != nil {
			return s.failApply(j, err, sink)
		}
		index := journalIndex(j, op.ID)
		jo := &j.Operations[index]
		if err := verifyParent(root, op.Destination, j.ParentFingerprints); err != nil {
			return s.failApply(j, withOperation(err, op.ID), sink)
		}
		if exists, _, err := securePathExists(root, op.Destination, j.ParentFingerprints); err != nil {
			return s.failApply(j, err, sink)
		} else if exists {
			return s.failApply(j, &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("directory %q was created by another process", op.Destination), OperationID: op.ID}, sink)
		}
		jo.DirectoryStatus = "creating"
		markJournalOperation(j, index)
		if err := writeJournal(j); err != nil {
			return cloneRecord(j.Record), err
		}
		if err := hitFailpoint(j, "before_mkdir"); err != nil {
			return s.failApply(j, err, sink)
		}
		fp, err := secureMkdir(root, op.Destination, os.FileMode(jo.DirectoryMode), j.ParentFingerprints)
		if err != nil {
			return s.failApply(j, withOperation(txErrorCause("mkdir_failed", fmt.Sprintf("could not create directory %q", op.Destination), err), op.ID), sink)
		}
		if err := hitFailpoint(j, "after_mkdir"); err != nil {
			return s.failApply(j, err, sink)
		}
		if rootFP.Device != 0 && fp.Device != rootFP.Device {
			return s.failApply(j, &plans.Error{Code: "cross_volume", Message: fmt.Sprintf("directory %q is on another volume", op.Destination), OperationID: op.ID}, sink)
		}
		jo.DirectoryFingerprint = fp
		jo.Operation.Fingerprint = fp
		jo.DirectoryStatus = "created"
		setJournalParent(j, op.Destination, fp)
		updateRecordOperation(j, op.ID, jo.Operation)
		markJournalOperation(j, index)
		if err := writeJournal(j); err != nil {
			return s.failApply(j, err, sink)
		}
		progress(sink, "directories", completed+1, len(directories), op.Destination)
	}

	j.State = StatusPlacing
	j.Record.Status = StatusPlacing
	for start := 0; start < len(moves); start += moveJournalBatchSize {
		end := min(start+moveJournalBatchSize, len(moves))
		batch := moves[start:end]
		for _, index := range batch {
			j.Operations[index].MoveStatus = "placing"
			markJournalOperation(j, index)
		}
		if err := writeJournal(j); err != nil {
			return cloneRecord(j.Record), err
		}
		for offset, index := range batch {
			completed := start + offset
			if err := waitBoundary(ctx); err != nil {
				return s.failApply(j, err, sink)
			}
			jo := &j.Operations[index]
			op := jo.Operation
			if err := verifyParent(root, op.Destination, j.ParentFingerprints); err != nil {
				return s.failApply(j, withOperation(err, op.ID), sink)
			}
			if exists, _, err := securePathExists(root, op.Destination, j.ParentFingerprints); err != nil {
				return s.failApply(j, err, sink)
			} else if exists {
				return s.failApply(j, &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("destination %q became occupied", op.Destination), OperationID: op.ID}, sink)
			}
			if err := verifyExpectedFileContext(ctx, root, jo.StagePath, op.Fingerprint, j.ParentFingerprints); err != nil {
				return s.failApply(j, withOperation(err, op.ID), sink)
			}
			if op.Kind == "dedupe" && p.Mode != "undo" {
				candidate, mode, err := secureSnapshotContext(ctx, root, jo.StagePath, true, j.ParentFingerprints)
				if err != nil {
					return s.failApply(j, withOperation(err, op.ID), sink)
				}
				if !mode.IsRegular() {
					return s.failApply(j, &plans.Error{Code: "source_unavailable", Message: "duplicate candidate is no longer a regular file", OperationID: op.ID}, sink)
				}
				if err := validateDuplicateKeeper(ctx, root, p, ops, op, candidate, rootFP); err != nil {
					return s.failApply(j, withOperation(err, op.ID), sink)
				}
			}
			if err := hitFailpoint(j, "before_place_move"); err != nil {
				return s.failApply(j, err, sink)
			}
			if err := secureRename(root, jo.StagePath, op.Destination, j.ParentFingerprints, op.Fingerprint); err != nil {
				return s.failApply(j, withOperation(txErrorCause("place_failed", fmt.Sprintf("could not place %q", op.Destination), err), op.ID), sink)
			}
			if err := hitFailpoint(j, "after_place_move"); err != nil {
				return s.failApply(j, err, sink)
			}
			if err := verifyExpectedFileContext(ctx, root, op.Destination, op.Fingerprint, j.ParentFingerprints); err != nil {
				return s.failApply(j, withOperation(err, op.ID), sink)
			}
			jo.MoveStatus = "placed"
			markJournalOperation(j, index)
			progress(sink, "placing", completed+1, len(moves), op.Destination)
		}
		if err := syncMoveParents(j, batch, true); err != nil {
			return s.failApply(j, err, sink)
		}
		if err := writeJournal(j); err != nil {
			return s.failApply(j, err, sink)
		}
	}

	rmdirs := sortDirectoriesByDepth(journalOperations(j), "rmdir", true)
	if len(rmdirs) > 0 {
		if err := writeJournal(j); err != nil {
			return s.failApply(j, err, sink)
		}
	}
	for completed, op := range rmdirs {
		if err := waitBoundary(ctx); err != nil {
			return s.failApply(j, err, sink)
		}
		index := journalIndex(j, op.ID)
		jo := &j.Operations[index]
		if err := verifyParent(root, op.Destination, j.ParentFingerprints); err != nil {
			return s.failApply(j, withOperation(err, op.ID), sink)
		}
		if err := verifyExpectedDirectory(root, op.Destination, op.Fingerprint); err != nil {
			return s.failApply(j, withOperation(err, op.ID), sink)
		}
		empty, err := secureDirectoryEmpty(root, op.Destination, op.Fingerprint, j.ParentFingerprints)
		if err != nil {
			return s.failApply(j, withOperation(err, op.ID), sink)
		}
		if !empty {
			return s.failApply(j, &plans.Error{Code: "directory_not_empty", Message: fmt.Sprintf("directory %q is not empty", op.Destination), OperationID: op.ID}, sink)
		}
		jo.DirectoryStatus = "removing"
		markJournalOperation(j, index)
		if err := writeJournal(j); err != nil {
			return cloneRecord(j.Record), err
		}
		if err := hitFailpoint(j, "before_rmdir"); err != nil {
			return s.failApply(j, err, sink)
		}
		if err := secureRmdir(root, op.Destination, op.Fingerprint, j.ParentFingerprints); err != nil {
			return s.failApply(j, withOperation(txErrorCause("rmdir_failed", fmt.Sprintf("could not remove directory %q", op.Destination), err), op.ID), sink)
		}
		if err := hitFailpoint(j, "after_rmdir"); err != nil {
			return s.failApply(j, err, sink)
		}
		jo.DirectoryStatus = "removed"
		markJournalOperation(j, index)
		if err := writeJournal(j); err != nil {
			return s.failApply(j, err, sink)
		}
		progress(sink, "directories", completed+1, len(rmdirs), op.Destination)
	}

	j.State = StatusCommitted
	j.Record.Status = StatusCommitted
	if err := hitFailpoint(j, "before_commit"); err != nil {
		return s.failApply(j, err, sink)
	}
	if err := writeJournal(j); err != nil {
		return cloneRecord(j.Record), txErrorCause("commit_uncertain", "files were placed but the committed outcome could not be recorded", err)
	}
	if err := hitFailpoint(j, "after_commit"); err != nil {
		return cloneRecord(j.Record), err
	}
	progress(sink, "committed", len(moves), len(moves), "Transaction committed")
	return cloneRecord(j.Record), nil
}

func hitFailpoint(j *journal, name string) error {
	if j.fault == nil {
		return nil
	}
	return j.fault(name)
}

func selectedOperations(p plans.Plan, selected []string) ([]plans.Operation, error) {
	byID := make(map[string]plans.Operation, len(p.Operations))
	for _, op := range p.Operations {
		byID[op.ID] = op
	}
	seen := map[string]bool{}
	out := make([]plans.Operation, 0, len(selected))
	for _, id := range selected {
		if seen[id] {
			return nil, txError("invalid_selection", "selection contains duplicate operation identifiers")
		}
		seen[id] = true
		op, ok := byID[id]
		if !ok {
			return nil, &plans.Error{Code: "invalid_selection", Message: fmt.Sprintf("operation %q is not in this plan", id), OperationID: id}
		}
		out = append(out, op)
	}
	return out, nil
}

func prepareStorage(root string, rootFP plans.Fingerprint, id string) error {
	parents := map[string]plans.Fingerprint{"": rootFP}
	if err := ensureRelativeDirectory(root, ".sorta", 0700, rootFP.Device, parents); err != nil {
		return err
	}
	if fp, _, err := secureSnapshot(root, ".sorta", false, parents); err == nil {
		parents[".sorta"] = fp
	}
	if err := ensureRelativeDirectory(root, ".sorta/transactions", 0700, rootFP.Device, parents); err != nil {
		return err
	}
	if fp, _, err := secureSnapshot(root, ".sorta/transactions", false, parents); err == nil {
		parents[".sorta/transactions"] = fp
	}
	transactionDir := ".sorta/transactions/" + id
	exists, _, err := securePathExists(root, transactionDir, parents)
	if err != nil {
		return err
	}
	if exists {
		return txError("transaction_collision", "new transaction identifier already exists")
	}
	if _, err := secureMkdir(root, transactionDir, 0700, parents); err != nil {
		return txErrorCause("transaction_storage_failed", "could not create a unique transaction directory", err)
	}
	return nil
}

func moveOperationIndexes(j *journal) []int {
	indexes := make([]int, 0)
	for i, op := range j.Operations {
		if op.Operation.Kind == plans.KindMove || op.Operation.Kind == "rename" || op.Operation.Kind == "dedupe" {
			indexes = append(indexes, i)
		}
	}
	return indexes
}

const moveJournalBatchSize = 128

// syncMoveParents persists directory-entry changes once per distinct parent
// after the whole move phase. A durable intent for every move is written
// before the phase begins, so an interrupted phase can reconcile each source,
// staging, and destination path without syncing the same hot directories for
// every file.
func syncMoveParents(j *journal, indexes []int, placing bool) error {
	seen := make(map[string]struct{}, len(indexes)*2)
	for _, index := range indexes {
		jo := &j.Operations[index]
		paths := []string{jo.Operation.Source, jo.StagePath}
		if placing {
			paths = []string{jo.StagePath, jo.Operation.Destination}
		}
		for _, rel := range paths {
			parent := parentRel(rel)
			if _, ok := seen[parent]; ok {
				continue
			}
			seen[parent] = struct{}{}
			if err := secureSyncParent(j.Root, rel, j.ParentFingerprints); err != nil {
				return txErrorCause("directory_sync_failed", fmt.Sprintf("could not sync parent directory %q", parent), err)
			}
		}
	}
	return nil
}

func journalOperations(j *journal) []plans.Operation {
	ops := make([]plans.Operation, len(j.Operations))
	for i, op := range j.Operations {
		ops[i] = op.Operation
	}
	return ops
}

func journalIndex(j *journal, id string) int {
	for i := range j.Operations {
		if j.Operations[i].Operation.ID == id {
			return i
		}
	}
	return -1
}

func updateRecordOperation(j *journal, id string, op plans.Operation) {
	for i := range j.Record.Operations {
		if j.Record.Operations[i].ID == id {
			j.Record.Operations[i] = op
			return
		}
	}
}

func cloneOperations(ops []plans.Operation) []plans.Operation {
	copy := append([]plans.Operation(nil), ops...)
	for i := range copy {
		copy[i].DependsOn = append([]string(nil), ops[i].DependsOn...)
	}
	return copy
}

func verifyExpectedFile(root, rel string, expected plans.Fingerprint) error {
	return verifyExpectedFileContext(context.Background(), root, rel, expected, nil)
}

func verifyExpectedFileContext(ctx context.Context, root, rel string, expected plans.Fingerprint, parents map[string]plans.Fingerprint) error {
	requireHash := expected.SHA256 != ""
	actual, mode, err := secureSnapshotContext(ctx, root, rel, requireHash, parents)
	if err != nil {
		return err
	}
	if !mode.IsRegular() {
		return txError("file_changed", fmt.Sprintf("path %q is no longer a regular file", rel))
	}
	if !equalFingerprint(expected, actual, requireHash) {
		return txError("file_changed", fmt.Sprintf("file at %q no longer matches its planned fingerprint", rel))
	}
	return nil
}

func verifyExpectedDirectory(root, rel string, expected plans.Fingerprint) error {
	actual, mode, err := secureSnapshot(root, rel, false, nil)
	if err != nil {
		return err
	}
	if !mode.IsDir() {
		return txError("directory_changed", fmt.Sprintf("directory %q is missing or changed", rel))
	}
	if !directoryIdentityEqual(expected, actual) {
		return txError("directory_changed", fmt.Sprintf("directory %q has a different identity", rel))
	}
	return nil
}

func (s *Store) failApply(j *journal, cause error, sink func(plans.Progress)) (Record, error) {
	j.State = StatusRollingBack
	j.Record.Status = StatusRollingBack
	if err := writeJournal(j); err != nil {
		j.Record.Warnings = append(j.Record.Warnings, "Could not persist rollback intent: "+err.Error())
		j.State = StatusNeedsAttention
		j.Record.Status = StatusNeedsAttention
		_ = writeJournal(j)
		return cloneRecord(j.Record), txErrorCause("recovery_required", "transaction failed and rollback intent could not be recorded", cause)
	}
	progress(sink, "rolling_back", 0, len(j.Operations), "Restoring files to their original paths")
	if err := rollbackJournal(j); err != nil {
		j.State = StatusNeedsAttention
		j.Record.Status = StatusNeedsAttention
		j.Record.Warnings = append(j.Record.Warnings, "Rollback needs attention: "+err.Error())
		_ = writeJournal(j)
		return cloneRecord(j.Record), txErrorCause("recovery_required", "transaction failed and could not be fully rolled back", cause)
	}
	j.State = StatusRolledBack
	j.Record.Status = StatusRolledBack
	j.Record.Warnings = append(j.Record.Warnings, "Transaction was rolled back: "+cause.Error())
	if err := writeJournal(j); err != nil {
		return cloneRecord(j.Record), txErrorCause("recovery_required", "files were restored but rollback outcome could not be recorded", err)
	}
	progress(sink, "rolled_back", 0, len(j.Operations), "Transaction rolled back")
	if errors.Is(cause, context.Canceled) || errors.Is(cause, context.DeadlineExceeded) {
		return cloneRecord(j.Record), &plans.Error{Code: "cancelled", Message: "transaction was cancelled and rolled back", RecoveryAction: "review the plan and try again"}
	}
	return cloneRecord(j.Record), cause
}

func (s *Store) validateUndoLatest(root, id string) error {
	journals, err := readAllJournals(root)
	if err != nil {
		return err
	}
	undone := map[string]bool{}
	byID := map[string]*journal{}
	for _, j := range journals {
		byID[j.Record.ID] = j
		if j.Record.Status == StatusCommitted && j.Record.UndoOf != "" {
			undone[j.Record.UndoOf] = true
		}
	}
	target, ok := byID[id]
	if !ok || target.Record.Status != StatusCommitted || target.Record.UndoOf != "" {
		return txError("not_undoable", "undo target is missing or is not committed")
	}
	if undone[id] {
		return txError("already_undone", "transaction has already been undone")
	}
	for _, j := range journals {
		if j.Record.Status == StatusCommitted && j.Record.UndoOf == "" && !undone[j.Record.ID] {
			if j.Record.ID != id {
				return txError("not_latest_transaction", "only the latest eligible transaction can be undone")
			}
			return nil
		}
	}
	return txError("no_undoable_transaction", "no committed transaction is available to undo")
}
