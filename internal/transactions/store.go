package transactions

import (
	"context"
	"errors"
	"fmt"
	"sort"
	"strings"

	"github.com/electr1fy0/sorta/internal/plans"
)

func New(dataDir string) *Store {
	return &Store{dataDir: dataDir}
}

// WithMutationLock serializes legacy mutation paths with durable transactions.
func (s *Store) WithMutationLock(ctx context.Context, fn func() error) error {
	if fn == nil {
		return txError("invalid_callback", "mutation callback cannot be nil")
	}
	release, err := s.acquireMutation(ctx)
	if err != nil {
		return err
	}
	defer release()
	if err := waitBoundary(ctx); err != nil {
		return err
	}
	return fn()
}

// Validate checks a plan selection against current filesystem identities. It
// is read-only and does not create .sorta or other files in the selected tree.
func (s *Store) Validate(ctx context.Context, p plans.Plan, selected []string) ([]plans.Operation, error) {
	if err := waitBoundary(ctx); err != nil {
		return nil, err
	}
	root, rootFP, err := canonicalRoot(p.Root)
	if err != nil {
		return nil, err
	}
	if !rootIdentityEqual(p.RootFingerprint, rootFP) {
		return nil, txError("stale_plan", "selected root identity changed after planning")
	}
	return validateSelection(ctx, root, p, selected)
}

func validateSelection(ctx context.Context, root string, p plans.Plan, selected []string) ([]plans.Operation, error) {
	if p.ID == "" {
		return nil, txError("invalid_plan", "plan identifier cannot be empty")
	}
	if p.UndoOf != "" && !validID(p.UndoOf) {
		return nil, txError("invalid_plan", "undo transaction reference is invalid")
	}
	byID := make(map[string]plans.Operation, len(p.Operations))
	for _, op := range p.Operations {
		if op.ID == "" || byID[op.ID].ID != "" {
			return nil, txError("invalid_plan", "plan contains an empty or duplicate operation identifier")
		}
		byID[op.ID] = op
	}
	selectedSet := make(map[string]bool, len(selected))
	for _, id := range selected {
		if id == "" || selectedSet[id] {
			return nil, txError("invalid_selection", "selection contains an empty or duplicate operation identifier")
		}
		if _, ok := byID[id]; !ok {
			return nil, &plans.Error{Code: "invalid_selection", Message: fmt.Sprintf("operation %q is not in this plan", id), OperationID: id}
		}
		selectedSet[id] = true
	}
	ops := make([]plans.Operation, 0, len(selectedSet))
	for _, op := range p.Operations {
		if selectedSet[op.ID] {
			ops = append(ops, op)
		}
	}
	if len(ops) != len(selectedSet) {
		return nil, txError("invalid_selection", "selection contains an unknown operation")
	}
	for _, op := range ops {
		for _, dependency := range op.DependsOn {
			if _, exists := byID[dependency]; !exists {
				return nil, &plans.Error{Code: "invalid_plan", Message: fmt.Sprintf("operation %q depends on unknown operation %q", op.ID, dependency), OperationID: op.ID}
			}
			if !selectedSet[dependency] {
				return nil, &plans.Error{Code: "dependency_required", Message: fmt.Sprintf("operation %q requires operation %q", op.ID, dependency), OperationID: op.ID}
			}
		}
	}
	duplicateGroups := make(map[string]bool, len(p.DuplicateGroups))
	for _, group := range p.DuplicateGroups {
		duplicateGroups[group.ID] = true
	}
	groupTotal := map[string]int{}
	groupSelected := map[string]int{}
	for _, op := range p.Operations {
		if op.GroupID == "" || op.Kind == "dedupe" || duplicateGroups[op.GroupID] {
			continue
		}
		groupTotal[op.GroupID]++
		if selectedSet[op.ID] {
			groupSelected[op.GroupID]++
		}
	}
	for groupID, total := range groupTotal {
		selectedCount := groupSelected[groupID]
		if selectedCount > 0 && selectedCount != total {
			return nil, &plans.Error{Code: "dependency_required", Message: fmt.Sprintf("all operations in group %q must be selected together", groupID)}
		}
	}
	if err := validateDependencyGraph(ops); err != nil {
		return nil, err
	}
	if len(ops) == 0 {
		return ops, nil
	}
	return validateOperations(ctx, root, p, ops)
}

func validateDependencyGraph(ops []plans.Operation) error {
	deps := make(map[string][]string, len(ops))
	for _, op := range ops {
		deps[op.ID] = op.DependsOn
	}
	state := map[string]uint8{}
	var visit func(string) error
	visit = func(id string) error {
		switch state[id] {
		case 1:
			return txError("invalid_plan", "operation dependencies contain a cycle")
		case 2:
			return nil
		}
		state[id] = 1
		for _, dep := range deps[id] {
			if _, ok := deps[dep]; ok {
				if err := visit(dep); err != nil {
					return err
				}
			}
		}
		state[id] = 2
		return nil
	}
	for id := range deps {
		if err := visit(id); err != nil {
			return err
		}
	}
	return nil
}

func (s *Store) History(ctx context.Context, root string) ([]Record, error) {
	return s.readRecords(ctx, root)
}

func (s *Store) Inspect(ctx context.Context, root string) ([]Record, error) {
	records, err := s.readRecords(ctx, root)
	if err != nil {
		return nil, err
	}
	pending := make([]Record, 0)
	for _, record := range records {
		if record.Status != StatusCommitted && record.Status != StatusRecovered && record.Status != StatusRolledBack {
			pending = append(pending, record)
		}
	}
	return pending, nil
}

func (s *Store) readRecords(ctx context.Context, rootPath string) ([]Record, error) {
	if err := waitBoundary(ctx); err != nil {
		return nil, err
	}
	root, _, err := canonicalRoot(rootPath)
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
	records := make([]Record, 0, len(journals))
	for _, j := range journals {
		records = append(records, cloneRecord(j.Record))
	}
	sort.SliceStable(records, func(i, j int) bool { return records[i].CreatedAt.After(records[j].CreatedAt) })
	return records, nil
}

func (s *Store) UndoPlan(ctx context.Context, rootPath, id string) (plans.Plan, error) {
	if err := waitBoundary(ctx); err != nil {
		return plans.Plan{}, err
	}
	root, rootFP, err := canonicalRoot(rootPath)
	if err != nil {
		return plans.Plan{}, err
	}
	if err := checkLegacyTransactions(root); err != nil {
		return plans.Plan{}, err
	}
	if !validID(id) {
		return plans.Plan{}, txError("invalid_transaction", "transaction identifier is invalid")
	}
	journals, err := readAllJournals(root)
	if err != nil {
		return plans.Plan{}, err
	}
	byID := make(map[string]*journal, len(journals))
	undone := map[string]bool{}
	for _, j := range journals {
		byID[j.Record.ID] = j
		if j.Record.UndoOf != "" && j.Record.Status == StatusCommitted {
			undone[j.Record.UndoOf] = true
		}
	}
	target, ok := byID[id]
	if !ok {
		return plans.Plan{}, txError("transaction_not_found", fmt.Sprintf("transaction %q was not found", id))
	}
	if target.Record.Status != StatusCommitted || target.Record.UndoOf != "" {
		return plans.Plan{}, txError("not_undoable", "only a committed file transaction can be undone")
	}
	if undone[id] {
		return plans.Plan{}, txError("already_undone", "transaction has already been undone")
	}
	var latest *journal
	for _, j := range journals {
		if j.Record.Status == StatusCommitted && j.Record.UndoOf == "" && !undone[j.Record.ID] {
			latest = j
			break
		}
	}
	if latest == nil {
		return plans.Plan{}, txError("no_undoable_transaction", "no committed transaction is available to undo")
	}
	if latest.Record.ID != id {
		return plans.Plan{}, &plans.Error{Code: "not_latest_transaction", Message: fmt.Sprintf("transaction %q cannot be undone until newer transaction %q is undone", id, latest.Record.ID)}
	}
	planID, err := newID()
	if err != nil {
		return plans.Plan{}, err
	}
	undo := plans.Plan{
		ID:              planID,
		Root:            root,
		Mode:            "undo",
		RootFingerprint: rootFP,
		CreatedAt:       nowUTC(),
		UndoOf:          id,
		Summary:         fmt.Sprintf("Undo transaction %s", id),
	}
	moveIDs := make([]string, 0)
	for i := len(target.Record.Operations) - 1; i >= 0; i-- {
		op := target.Record.Operations[i]
		switch op.Kind {
		case plans.KindMove, "rename", "dedupe":
			undoID, err := newID()
			if err != nil {
				return plans.Plan{}, err
			}
			reverse := plans.Operation{
				ID:          "undo_" + undoID,
				Kind:        op.Kind,
				Source:      op.Destination,
				Destination: op.Source,
				Size:        op.Size,
				Fingerprint: op.Fingerprint,
				Reason:      "Undo: " + op.Reason,
				GroupID:     op.GroupID,
			}
			undo.Operations = append(undo.Operations, reverse)
			moveIDs = append(moveIDs, reverse.ID)
		case plans.KindMkdir:
			if op.Fingerprint.Inode == 0 {
				return plans.Plan{}, txError("not_undoable", fmt.Sprintf("created directory %q has no recorded identity", op.Destination))
			}
			undoID, err := newID()
			if err != nil {
				return plans.Plan{}, err
			}
			remove := plans.Operation{
				ID:          "undo_" + undoID,
				Kind:        "rmdir",
				Destination: op.Destination,
				Fingerprint: op.Fingerprint,
				Reason:      "Remove directory created by transaction",
			}
			remove.DependsOn = append([]string(nil), moveIDs...)
			undo.Operations = append(undo.Operations, remove)
		}
	}
	if len(undo.Operations) == 0 {
		return plans.Plan{}, txError("not_undoable", "transaction contains no reversible file operations")
	}
	// Directory removals must follow all moves, even when the original plan
	// interleaved mkdir operations with file changes.
	moves := make([]plans.Operation, 0, len(undo.Operations))
	dirs := make([]plans.Operation, 0, len(undo.Operations))
	for _, op := range undo.Operations {
		if op.Kind == "rmdir" {
			dirs = append(dirs, op)
		} else {
			moves = append(moves, op)
		}
	}
	undo.Operations = append(moves, dirs...)
	selected := make([]string, len(undo.Operations))
	for i, op := range undo.Operations {
		selected[i] = op.ID
	}
	if _, err := validateSelection(ctx, root, undo, selected); err != nil {
		return plans.Plan{}, err
	}
	return undo, nil
}

func cloneRecord(record Record) Record {
	copy := record
	copy.Operations = append([]plans.Operation(nil), record.Operations...)
	for i := range copy.Operations {
		copy.Operations[i].DependsOn = append([]string(nil), record.Operations[i].DependsOn...)
	}
	copy.Warnings = append([]string(nil), record.Warnings...)
	return copy
}

var (
	errAlreadyUndone = errors.New("transaction already undone")
	errNotLatest     = errors.New("transaction is not latest")
)

func isStateTerminal(state string) bool {
	switch state {
	case StatusCommitted, StatusRecovered, StatusRolledBack, StatusNeedsAttention:
		return true
	default:
		return false
	}
}

func isUndoOf(record Record, id string) bool { return strings.TrimSpace(record.UndoOf) == id }
