package transactions

import (
	"context"
	"fmt"

	"github.com/electr1fy0/sorta/internal/plans"
)

func (s *Store) Recover(ctx context.Context, rootPath string, sink func(plans.Progress)) ([]Record, error) {
	unlock, err := s.acquireMutation(ctx)
	if err != nil {
		return nil, err
	}
	defer unlock()
	root, rootFP, err := canonicalRoot(rootPath)
	if err != nil {
		return nil, err
	}
	if err := checkLegacyTransactions(root); err != nil {
		return nil, err
	}
	journals, err := readAllJournals(root)
	if err != nil {
		return nil, err
	}
	records := make([]Record, 0)
	for _, j := range journals {
		j.fault = s.fault
		if err := waitBoundary(ctx); err != nil {
			return records, err
		}
		if j.State == StatusCommitted || j.State == StatusRecovered || j.State == StatusRolledBack {
			continue
		}
		if !rootIdentityEqual(j.RootFingerprint, rootFP) {
			return records, txError("root_changed", "transaction root identity changed before recovery")
		}
		progress(sink, "recovery", len(records), len(journals), fmt.Sprintf("Recovering transaction %s", j.Record.ID))
		if err := recoverJournal(j, sink, false); err != nil {
			records = append(records, cloneRecord(j.Record))
			continue
		}
		records = append(records, cloneRecord(j.Record))
	}
	return records, nil
}

// recoverJournal always rolls an incomplete transaction back to its original
// paths. The retry flag is used by an idempotent Apply retry, which reports the
// durable rollback outcome instead of replaying the mutation.
func recoverJournal(j *journal, sink func(plans.Progress), retry bool) error {
	switch j.State {
	case StatusCommitted, StatusRecovered, StatusRolledBack:
		return nil
	}
	j.State = StatusRollingBack
	j.Record.Status = StatusRollingBack
	if err := writeJournal(j); err != nil {
		return err
	}
	progress(sink, "rolling_back", 0, len(j.Operations), "Restoring interrupted transaction")
	if err := rollbackJournal(j); err != nil {
		j.State = StatusNeedsAttention
		j.Record.Status = StatusNeedsAttention
		j.Record.Warnings = append(j.Record.Warnings, "Recovery needs attention: "+err.Error())
		if saveErr := writeJournal(j); saveErr != nil {
			return txErrorCause("recovery_required", "recovery stopped and its status could not be saved", saveErr)
		}
		return txErrorCause("recovery_required", "interrupted transaction needs attention", err)
	}
	if retry {
		j.State = StatusRolledBack
		j.Record.Status = StatusRolledBack
		j.Record.Warnings = append(j.Record.Warnings, "An uncertain apply request was recovered by restoring original paths; it was not replayed.")
	} else {
		j.State = StatusRecovered
		j.Record.Status = StatusRecovered
		j.Record.Warnings = append(j.Record.Warnings, "Interrupted transaction was recovered by restoring original paths.")
	}
	if err := writeJournal(j); err != nil {
		j.State = StatusNeedsAttention
		j.Record.Status = StatusNeedsAttention
		j.Record.Warnings = append(j.Record.Warnings, "Restoration completed but the recovered outcome could not be saved: "+err.Error())
		_ = writeJournal(j)
		return txErrorCause("recovery_required", "files were restored but recovery status could not be recorded", err)
	}
	progress(sink, j.State, len(j.Operations), len(j.Operations), "Interrupted transaction recovered")
	return nil
}
