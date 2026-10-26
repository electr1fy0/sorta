package transactions

import (
	"context"
	"errors"
	"fmt"
	"os"
	"sort"
	"strings"

	"golang.org/x/text/cases"
	"golang.org/x/text/unicode/norm"

	"github.com/electr1fy0/sorta/internal/plans"
)

func validateOperations(ctx context.Context, root string, p plans.Plan, ops []plans.Operation) ([]plans.Operation, error) {
	rootFP, err := plans.Snapshot(root, false)
	if err != nil {
		return nil, err
	}
	moves := make(map[string]plans.Operation, len(ops))
	sourceKeys := make(map[string][]plans.Operation, len(ops))
	mkdirs := make(map[string]plans.Operation, len(ops))
	destinationKeys := map[string]string{}
	directoryKeys := map[string]string{}
	for _, op := range ops {
		if err := waitBoundary(ctx); err != nil {
			return nil, err
		}
		switch op.Kind {
		case plans.KindMove, "rename", "dedupe":
			if err := validateOperationPath(op.Source, true); err != nil {
				return nil, withOperation(err, op.ID)
			}
			if err := validateOperationPath(op.Destination, true); err != nil {
				return nil, withOperation(err, op.ID)
			}
			if op.Source == op.Destination {
				return nil, &plans.Error{Code: "invalid_plan", Message: "source and destination are identical", OperationID: op.ID}
			}
			if op.Kind == "dedupe" && (p.Mode != "undo" && op.Fingerprint.SHA256 == "") {
				return nil, &plans.Error{Code: "invalid_plan", Message: "duplicate moves require a full content fingerprint", OperationID: op.ID}
			}
			if _, duplicate := moves[op.Source]; duplicate {
				return nil, &plans.Error{Code: "invalid_plan", Message: fmt.Sprintf("multiple operations use source %q", op.Source), OperationID: op.ID}
			}
			if aliases := sourceKeys[normalizedPathKey(op.Source)]; len(aliases) > 0 {
				return nil, &plans.Error{Code: "invalid_plan", Message: fmt.Sprintf("source %q aliases another selected source on a case-folding or Unicode-normalizing volume", op.Source), OperationID: op.ID}
			}
			moves[op.Source] = op
			sourceKeys[normalizedPathKey(op.Source)] = append(sourceKeys[normalizedPathKey(op.Source)], op)
			key := normalizedPathKey(op.Destination)
			if prior, duplicate := destinationKeys[key]; duplicate {
				return nil, &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("operations %q and %q have colliding destinations", prior, op.ID), OperationID: op.ID}
			}
			if prior, duplicate := directoryKeys[key]; duplicate {
				return nil, &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("file destination %q conflicts with directory operation %q", op.Destination, prior), OperationID: op.ID}
			}
			destinationKeys[key] = op.ID
		case plans.KindMkdir:
			if err := validateOperationPath(op.Destination, true); err != nil {
				return nil, withOperation(err, op.ID)
			}
			key := normalizedPathKey(op.Destination)
			if prior, duplicate := directoryKeys[key]; duplicate {
				return nil, &plans.Error{Code: "invalid_plan", Message: fmt.Sprintf("directory operations %q and %q collide", prior, op.ID), OperationID: op.ID}
			}
			if prior, duplicate := destinationKeys[key]; duplicate {
				return nil, &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("directory destination %q conflicts with file operation %q", op.Destination, prior), OperationID: op.ID}
			}
			directoryKeys[key] = op.ID
			mkdirs[op.Destination] = op
		case "rmdir":
			if err := validateOperationPath(op.Destination, true); err != nil {
				return nil, withOperation(err, op.ID)
			}
			key := normalizedPathKey(op.Destination)
			if prior, duplicate := destinationKeys[key]; duplicate {
				return nil, &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("directory removal %q conflicts with file operation %q", op.Destination, prior), OperationID: op.ID}
			}
			if prior, duplicate := directoryKeys[key]; duplicate {
				return nil, &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("directory removal %q conflicts with directory operation %q", op.Destination, prior), OperationID: op.ID}
			}
			directoryKeys[key] = op.ID
		default:
			return nil, &plans.Error{Code: "unsupported_operation", Message: fmt.Sprintf("operation kind %q is unsupported", op.Kind), OperationID: op.ID}
		}
	}
	for _, op := range ops {
		switch op.Kind {
		case plans.KindMove, "rename", "dedupe":
			if err := waitBoundary(ctx); err != nil {
				return nil, err
			}
			actual, mode, err := secureSnapshotContext(ctx, root, op.Source, op.Fingerprint.SHA256 != "", nil)
			if err != nil {
				return nil, withOperation(err, op.ID)
			}
			if !mode.IsRegular() {
				return nil, &plans.Error{Code: "source_unavailable", Message: fmt.Sprintf("source %q is not a regular file", op.Source), OperationID: op.ID}
			}
			if !equalFingerprint(op.Fingerprint, actual, op.Fingerprint.SHA256 != "") {
				return nil, &plans.Error{Code: "stale_plan", Message: fmt.Sprintf("source %q changed after planning", op.Source), OperationID: op.ID}
			}
			if rootFP.Device != 0 && actual.Device != rootFP.Device {
				return nil, &plans.Error{Code: "cross_volume", Message: fmt.Sprintf("source %q is on another volume", op.Source), OperationID: op.ID}
			}
			if op.Size != 0 && op.Size != actual.Size {
				return nil, &plans.Error{Code: "stale_plan", Message: fmt.Sprintf("source %q size changed after planning", op.Source), OperationID: op.ID}
			}
			if op.Kind == "dedupe" && p.Mode != "undo" {
				if err := validateDuplicateKeeper(ctx, root, p, ops, op, actual, rootFP); err != nil {
					return nil, withOperation(err, op.ID)
				}
			}
		case plans.KindMkdir:
			exists, _, err := securePathExists(root, op.Destination, nil)
			if err != nil {
				return nil, withOperation(err, op.ID)
			}
			if exists {
				return nil, &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("directory destination %q already exists", op.Destination), OperationID: op.ID}
			}
		case "rmdir":
			actual, mode, err := secureSnapshotContext(ctx, root, op.Destination, false, nil)
			if err != nil {
				return nil, withOperation(err, op.ID)
			}
			if !mode.IsDir() || !directoryIdentityEqual(op.Fingerprint, actual) {
				return nil, &plans.Error{Code: "stale_plan", Message: fmt.Sprintf("directory %q changed after undo was planned", op.Destination), OperationID: op.ID}
			}
			if rootFP.Device != 0 && actual.Device != rootFP.Device {
				return nil, &plans.Error{Code: "cross_volume", Message: fmt.Sprintf("directory %q is on another volume", op.Destination), OperationID: op.ID}
			}
		}
	}
	for _, op := range ops {
		if op.Kind != plans.KindMove && op.Kind != "rename" && op.Kind != "dedupe" {
			continue
		}
		if err := waitBoundary(ctx); err != nil {
			return nil, err
		}
		exists, mode, err := securePathExists(root, op.Destination, nil)
		if err != nil {
			return nil, withOperation(err, op.ID)
		}
		if exists {
			if !mode.IsRegular() {
				return nil, &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("destination %q is not a regular file", op.Destination), OperationID: op.ID}
			}
			// On case-insensitive volumes, a case-only destination lookup can
			// resolve to the selected source. It is safe because every selected
			// source is staged before any final placement.
			aliases := sourceKeys[normalizedPathKey(op.Destination)]
			if len(aliases) == 0 {
				return nil, &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("destination %q already exists", op.Destination), OperationID: op.ID}
			}
			actual, _, err := secureSnapshotContext(ctx, root, op.Destination, false, nil)
			if err != nil {
				return nil, withOperation(err, op.ID)
			}
			matched := false
			for _, sourceOp := range aliases {
				if sameObject(sourceOp.Fingerprint, actual) {
					matched = true
					break
				}
			}
			if !matched {
				return nil, &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("destination %q is occupied by a different file", op.Destination), OperationID: op.ID}
			}
		}
		if err := validatePlannedParents(root, op.Destination, mkdirs, rootFP.Device); err != nil {
			return nil, withOperation(err, op.ID)
		}
	}
	for _, op := range ops {
		if op.Kind == plans.KindMkdir || op.Kind == "rmdir" {
			if err := validatePlannedParents(root, op.Destination, mkdirs, rootFP.Device); err != nil {
				return nil, withOperation(err, op.ID)
			}
		}
	}
	return ops, nil
}

func validateDuplicateKeeper(ctx context.Context, root string, p plans.Plan, selected []plans.Operation, op plans.Operation, candidate, rootFP plans.Fingerprint) error {
	if op.GroupID == "" || !internalPathAllowed(op.Destination) {
		return txError("invalid_plan", "dedupe operations need a duplicate group and a holding destination")
	}
	var group *plans.DuplicateGroup
	for i := range p.DuplicateGroups {
		if p.DuplicateGroups[i].ID == op.GroupID {
			group = &p.DuplicateGroups[i]
			break
		}
	}
	if group == nil || group.Keeper == "" {
		return txError("invalid_plan", fmt.Sprintf("duplicate group %q has no keeper", op.GroupID))
	}
	for _, selectedOp := range selected {
		if selectedOp.Source == group.Keeper && (selectedOp.Kind == plans.KindMove || selectedOp.Kind == "rename" || selectedOp.Kind == "dedupe") {
			return txError("unsupported_duplicate_plan", fmt.Sprintf("keeper %q is also moved by this selection", group.Keeper))
		}
	}
	if err := validateOperationPath(group.Keeper, false); err != nil {
		return err
	}
	member := false
	keeperListed := false
	for _, name := range group.Members {
		if name == op.Source {
			member = true
		}
		if name == group.Keeper {
			keeperListed = true
		}
	}
	if !member || !keeperListed || op.Source == group.Keeper {
		return txError("invalid_plan", "duplicate group does not contain both the candidate and a distinct keeper")
	}
	candidateExpected, ok := group.Fingerprints[op.Source]
	if !ok || candidateExpected.SHA256 == "" || !equalFingerprint(candidateExpected, op.Fingerprint, true) {
		return txError("invalid_plan", fmt.Sprintf("duplicate candidate %q has no matching full fingerprint", op.Source))
	}
	keeperExpected, ok := group.Fingerprints[group.Keeper]
	if !ok || keeperExpected.SHA256 == "" {
		return txError("invalid_plan", fmt.Sprintf("duplicate keeper %q has no full fingerprint", group.Keeper))
	}
	keeper, mode, err := secureSnapshotContext(ctx, root, group.Keeper, true, nil)
	if err != nil {
		return txErrorCause("keeper_unavailable", fmt.Sprintf("duplicate keeper %q cannot be verified", group.Keeper), err)
	}
	if !mode.IsRegular() || !equalFingerprint(keeperExpected, keeper, true) || keeper.SHA256 != op.Fingerprint.SHA256 || keeper.Size != candidate.Size {
		return txError("stale_plan", fmt.Sprintf("duplicate keeper %q no longer matches candidate %q", group.Keeper, op.Source))
	}
	if rootFP.Device != 0 && keeper.Device != rootFP.Device {
		return txError("cross_volume", fmt.Sprintf("duplicate keeper %q is on another volume", group.Keeper))
	}
	if group.Size != 0 && group.Size != candidate.Size {
		return txError("invalid_plan", fmt.Sprintf("duplicate group %q has an inconsistent size", group.ID))
	}
	return nil
}

func normalizedPathKey(value string) string {
	folded := cases.Fold().String(norm.NFC.String(value))
	return norm.NFC.String(folded)
}

func validatePlannedParents(root, rel string, mkdirs map[string]plans.Operation, rootDevice uint64) error {
	parent := parentRel(rel)
	if parent == "" {
		return nil
	}
	parts := strings.Split(parent, "/")
	current := ""
	for _, part := range parts {
		if current == "" {
			current = part
		} else {
			current += "/" + part
		}
		info, err := os.Lstat(pathOnRoot(root, current))
		if err == nil {
			if info.Mode()&os.ModeSymlink != 0 || !info.IsDir() {
				return txError("invalid_parent", fmt.Sprintf("parent %q is not a real directory", current))
			}
			fp, err := plans.Snapshot(pathOnRoot(root, current), false)
			if err != nil {
				return err
			}
			if rootDevice != 0 && fp.Device != rootDevice {
				return txError("cross_volume", fmt.Sprintf("parent directory %q is on another volume", current))
			}
			continue
		}
		if !os.IsNotExist(err) {
			return err
		}
		if current == ".sorta" && internalPathAllowed(rel) {
			continue
		}
		if _, planned := mkdirs[current]; !planned {
			return txError("missing_parent", fmt.Sprintf("parent directory %q does not exist and is not explicitly planned", current))
		}
	}
	return nil
}

func withOperation(err error, id string) error {
	var planErr *plans.Error
	if errors.As(err, &planErr) {
		copy := *planErr
		copy.OperationID = id
		return &copy
	}
	return &plans.Error{Code: "filesystem_error", Message: err.Error(), OperationID: id}
}

func sortDirectoriesByDepth(ops []plans.Operation, kind string, reverse bool) []plans.Operation {
	dirs := make([]plans.Operation, 0)
	for _, op := range ops {
		if op.Kind == kind {
			dirs = append(dirs, op)
		}
	}
	sort.SliceStable(dirs, func(i, j int) bool {
		di := strings.Count(dirs[i].Destination, "/")
		dj := strings.Count(dirs[j].Destination, "/")
		if reverse {
			return di > dj
		}
		return di < dj
	})
	return dirs
}
