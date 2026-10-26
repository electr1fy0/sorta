package transactions

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/electr1fy0/sorta/internal/plans"
)

const journalVersion = 1

type journalOperation struct {
	Operation            plans.Operation   `json:"operation"`
	StagePath            string            `json:"stage_path,omitempty"`
	MoveStatus           string            `json:"move_status,omitempty"`
	DirectoryStatus      string            `json:"directory_status,omitempty"`
	DirectoryFingerprint plans.Fingerprint `json:"directory_fingerprint,omitempty"`
	DirectoryMode        uint32            `json:"directory_mode,omitempty"`
}

type journal struct {
	Version            int                          `json:"version"`
	Root               string                       `json:"root"`
	RootFingerprint    plans.Fingerprint            `json:"root_fingerprint"`
	PlanID             string                       `json:"plan_id"`
	SelectionDigest    string                       `json:"selection_digest"`
	State              string                       `json:"state"`
	Record             Record                       `json:"record"`
	Operations         []journalOperation           `json:"operations"`
	ParentFingerprints map[string]plans.Fingerprint `json:"parent_fingerprints"`
	fault              func(string) error
	persistedState     *journalState
	dirtyOperations    map[int]struct{}
	dirtyParents       map[string]struct{}
	sequence           uint64
	truncateLogTo      int64
	trailingFragment   bool
	eventsMissing      bool
	writeBlocked       bool
}

type journalManifest struct {
	Version            int                          `json:"version"`
	Root               string                       `json:"root"`
	RootFingerprint    plans.Fingerprint            `json:"root_fingerprint"`
	PlanID             string                       `json:"plan_id"`
	SelectionDigest    string                       `json:"selection_digest"`
	Record             Record                       `json:"record"`
	Operations         []journalOperation           `json:"operations"`
	ParentFingerprints map[string]plans.Fingerprint `json:"parent_fingerprints"`
}

type journalState struct {
	State        string   `json:"state"`
	RecordStatus string   `json:"record_status"`
	Warnings     []string `json:"warnings,omitempty"`
}

type parentFingerprint struct {
	Path        string            `json:"path"`
	Fingerprint plans.Fingerprint `json:"fingerprint"`
}

type indexedJournalOperation struct {
	Index     int              `json:"index"`
	Operation journalOperation `json:"operation"`
}

type journalEvent struct {
	Version    int                       `json:"version"`
	Sequence   uint64                    `json:"sequence"`
	State      *journalState             `json:"state,omitempty"`
	Operations []indexedJournalOperation `json:"operations,omitempty"`
	Parents    []parentFingerprint       `json:"parents,omitempty"`
}

func (s *Store) rootTransactionsDir(root string) string {
	return filepath.Join(root, ".sorta", "transactions")
}

func (s *Store) transactionDir(root, id string) string {
	return filepath.Join(s.rootTransactionsDir(root), id)
}

func (s *Store) journalPath(root, id string) string {
	return filepath.Join(s.transactionDir(root, id), "journal.json")
}

func digestSelection(operations []plans.Operation) string {
	ids := make([]string, len(operations))
	for i, op := range operations {
		ids[i] = op.ID
	}
	sort.Strings(ids)
	data, _ := json.Marshal(ids)
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])
}

func writeJournal(j *journal) error {
	if j.writeBlocked {
		return txError("journal_io_uncertain", "transaction event log has an unresolved write error")
	}
	if j.Version != journalVersion {
		return txError("journal_version", "unsupported transaction journal version")
	}
	base := filepath.ToSlash(filepath.Join(".sorta", "transactions", j.Record.ID))
	if j.persistedState == nil {
		manifest := journalManifest{
			Version:            j.Version,
			Root:               j.Root,
			RootFingerprint:    j.RootFingerprint,
			PlanID:             j.PlanID,
			SelectionDigest:    j.SelectionDigest,
			Record:             cloneRecord(j.Record),
			Operations:         cloneJournalOperations(j.Operations),
			ParentFingerprints: cloneFingerprints(j.ParentFingerprints),
		}
		data, err := json.Marshal(manifest)
		if err != nil {
			return err
		}
		if err := atomicWriteRelative(j.Root, base+"/journal.json", data, j.ParentFingerprints); err != nil {
			return err
		}
		if err := createEmptyRelative(j.Root, base+"/events.ndjson", j.ParentFingerprints); err != nil {
			return err
		}
		state := currentJournalState(j)
		j.persistedState = &state
		j.dirtyOperations = nil
		j.dirtyParents = nil
		return nil
	}
	if len(j.Record.Operations) != len(j.Operations) {
		return txError("malformed_journal", "transaction operation count changed after journaling began")
	}
	event := journalEvent{Version: journalVersion, Sequence: j.sequence + 1}
	state := currentJournalState(j)
	if j.persistedState == nil || !journalStatesEqual(state, *j.persistedState) {
		event.State = &state
	}
	indices := make([]int, 0, len(j.dirtyOperations))
	for index := range j.dirtyOperations {
		if index < 0 || index >= len(j.Operations) {
			return txError("malformed_journal", "dirty operation index is out of range")
		}
		indices = append(indices, index)
	}
	sort.Ints(indices)
	for _, index := range indices {
		event.Operations = append(event.Operations, indexedJournalOperation{Index: index, Operation: j.Operations[index]})
	}
	parentNames := make([]string, 0, len(j.dirtyParents))
	for name := range j.dirtyParents {
		if _, ok := j.ParentFingerprints[name]; !ok {
			return txError("malformed_journal", "dirty parent fingerprint is missing")
		}
		parentNames = append(parentNames, name)
	}
	sort.Strings(parentNames)
	for _, name := range parentNames {
		event.Parents = append(event.Parents, parentFingerprint{Path: name, Fingerprint: j.ParentFingerprints[name]})
	}
	if event.State == nil && len(event.Operations) == 0 && len(event.Parents) == 0 {
		return nil
	}
	if j.eventsMissing {
		if err := createEmptyRelative(j.Root, base+"/events.ndjson", j.ParentFingerprints); err != nil {
			j.writeBlocked = true
			return err
		}
		j.eventsMissing = false
	}
	if j.trailingFragment {
		if err := truncateRelative(j.Root, base+"/events.ndjson", j.truncateLogTo, j.ParentFingerprints); err != nil {
			j.writeBlocked = true
			return err
		}
		j.trailingFragment = false
	}
	data, err := json.Marshal(event)
	if err != nil {
		return err
	}
	data = append(data, '\n')
	if err := appendRelative(j.Root, base+"/events.ndjson", data, j.ParentFingerprints); err != nil {
		j.writeBlocked = true
		return err
	}
	j.sequence = event.Sequence
	j.persistedState = &state
	j.dirtyOperations = nil
	j.dirtyParents = nil
	return nil
}

func currentJournalState(j *journal) journalState {
	return journalState{State: j.State, RecordStatus: j.Record.Status, Warnings: append([]string(nil), j.Record.Warnings...)}
}

func journalStatesEqual(a, b journalState) bool {
	if a.State != b.State || a.RecordStatus != b.RecordStatus || len(a.Warnings) != len(b.Warnings) {
		return false
	}
	for i := range a.Warnings {
		if a.Warnings[i] != b.Warnings[i] {
			return false
		}
	}
	return true
}

func markJournalOperation(j *journal, index int) {
	if j.dirtyOperations == nil {
		j.dirtyOperations = make(map[int]struct{})
	}
	j.dirtyOperations[index] = struct{}{}
}

func setJournalParent(j *journal, name string, fp plans.Fingerprint) {
	if j.dirtyParents == nil {
		j.dirtyParents = make(map[string]struct{})
	}
	j.ParentFingerprints[name] = fp
	j.dirtyParents[name] = struct{}{}
}

func cloneJournalOperations(ops []journalOperation) []journalOperation {
	copy := append([]journalOperation(nil), ops...)
	for i := range copy {
		copy[i].Operation.DependsOn = append([]string(nil), ops[i].Operation.DependsOn...)
	}
	return copy
}

func cloneFingerprints(in map[string]plans.Fingerprint) map[string]plans.Fingerprint {
	out := make(map[string]plans.Fingerprint, len(in))
	for name, fingerprint := range in {
		out[name] = fingerprint
	}
	return out
}

func readJournal(root, id string) (*journal, error) {
	if !validID(id) {
		return nil, txError("malformed_journal", "transaction directory has an invalid identifier")
	}
	dirRel := ".sorta/transactions/" + id
	_, dirMode, err := secureSnapshot(root, dirRel, false, nil)
	if err != nil {
		return nil, err
	}
	if !dirMode.IsDir() {
		return nil, txError("malformed_journal", fmt.Sprintf("transaction path %q is not a real directory", id))
	}
	manifest, err := readJSONFile[journalManifest](root, dirRel+"/journal.json")
	if err != nil {
		return nil, txErrorCause("malformed_journal", fmt.Sprintf("transaction %q manifest is invalid", id), err)
	}
	if len(manifest.Operations) != len(manifest.Record.Operations) {
		return nil, txError("malformed_journal", fmt.Sprintf("transaction %q has inconsistent operation data", id))
	}
	j := &journal{
		Version:            manifest.Version,
		Root:               manifest.Root,
		RootFingerprint:    manifest.RootFingerprint,
		PlanID:             manifest.PlanID,
		SelectionDigest:    manifest.SelectionDigest,
		State:              StatusPrepared,
		Record:             cloneRecord(manifest.Record),
		Operations:         cloneJournalOperations(manifest.Operations),
		ParentFingerprints: cloneFingerprints(manifest.ParentFingerprints),
	}
	events, eventsErr := secureReadFile(root, dirRel+"/events.ndjson")
	if eventsErr == nil {
		if err := replayJournalEvents(events, j); err != nil {
			return nil, txErrorCause("malformed_journal", fmt.Sprintf("transaction %q event log is invalid", id), err)
		}
	} else if errors.Is(eventsErr, os.ErrNotExist) {
		if exists, _, err := securePathExists(root, dirRel+"/staging", nil); err != nil {
			return nil, err
		} else if exists {
			return nil, txError("malformed_journal", fmt.Sprintf("transaction %q lost its event log after staging began", id))
		}
		j.eventsMissing = true
	} else {
		return nil, txErrorCause("malformed_journal", fmt.Sprintf("transaction %q event log is unavailable", id), eventsErr)
	}
	for i := range j.Operations {
		j.Record.Operations[i] = j.Operations[i].Operation
	}
	state := currentJournalState(j)
	j.persistedState = &state
	if err := validateJournal(j, root, id); err != nil {
		return nil, err
	}
	return j, nil
}

func replayJournalEvents(data []byte, j *journal) error {
	initialOperations := make([]plans.Operation, len(j.Operations))
	for i := range j.Operations {
		initialOperations[i] = j.Operations[i].Operation
	}
	if len(data) == 0 {
		return nil
	}
	completeLength := len(data)
	if data[len(data)-1] != '\n' {
		// A write that did not reach its newline is not a durable event. Mutations
		// only follow a successful synced append, so replay from the last line.
		completeLength = bytes.LastIndexByte(data, '\n') + 1
		j.trailingFragment = true
		j.truncateLogTo = int64(completeLength)
	}
	if completeLength == 0 {
		return nil
	}
	lines := bytes.Split(data[:completeLength], []byte{'\n'})
	for _, line := range lines[:len(lines)-1] {
		if len(line) == 0 {
			return fmt.Errorf("event log contains an empty line")
		}
		var event journalEvent
		if err := decodeStrictJSON(line, &event); err != nil {
			return err
		}
		if event.Version != journalVersion || event.Sequence != j.sequence+1 {
			return fmt.Errorf("invalid event version or sequence %d", event.Sequence)
		}
		if event.State == nil && len(event.Operations) == 0 && len(event.Parents) == 0 {
			return fmt.Errorf("event %d has no changes", event.Sequence)
		}
		if event.State != nil {
			if event.State.State != event.State.RecordStatus || !validJournalState(event.State.State) || !validJournalTransition(j.State, event.State.State) {
				return fmt.Errorf("event %d has an invalid transaction state transition", event.Sequence)
			}
			j.State = event.State.State
			j.Record.Status = event.State.RecordStatus
			j.Record.Warnings = append([]string(nil), event.State.Warnings...)
		}
		seenOps := map[int]bool{}
		for _, update := range event.Operations {
			if update.Index < 0 || update.Index >= len(j.Operations) || seenOps[update.Index] {
				return fmt.Errorf("invalid operation index %d", update.Index)
			}
			if !validOperationJournalUpdate(initialOperations[update.Index], update.Operation) {
				return fmt.Errorf("operation %d changed immutable plan data", update.Index)
			}
			seenOps[update.Index] = true
			j.Operations[update.Index] = update.Operation
		}
		seenParents := map[string]bool{}
		for _, update := range event.Parents {
			if seenParents[update.Path] || update.Path == "" {
				return fmt.Errorf("duplicate parent fingerprint %q", update.Path)
			}
			seenParents[update.Path] = true
			j.ParentFingerprints[update.Path] = update.Fingerprint
		}
		j.sequence = event.Sequence
	}
	return nil
}

func validJournalState(state string) bool {
	switch state {
	case StatusPrepared, StatusStaging, StatusPlacing, StatusCommitted, StatusRollingBack, StatusRecovered, StatusRolledBack, StatusNeedsAttention:
		return true
	default:
		return false
	}
}

func validJournalTransition(previous, next string) bool {
	if previous == next {
		return true
	}
	switch previous {
	case StatusPrepared:
		return next == StatusStaging || next == StatusRollingBack || next == StatusNeedsAttention
	case StatusStaging:
		return next == StatusPlacing || next == StatusRollingBack || next == StatusNeedsAttention
	case StatusPlacing:
		return next == StatusCommitted || next == StatusRollingBack || next == StatusNeedsAttention
	case StatusRollingBack:
		return next == StatusRecovered || next == StatusRolledBack || next == StatusNeedsAttention
	case StatusNeedsAttention:
		return next == StatusRollingBack
	case StatusCommitted, StatusRecovered, StatusRolledBack:
		return false
	default:
		return false
	}
}

func validOperationJournalUpdate(original plans.Operation, update journalOperation) bool {
	actual := update.Operation
	if actual.ID != original.ID || actual.Kind != original.Kind || actual.Source != original.Source || actual.Destination != original.Destination || actual.Size != original.Size || actual.Reason != original.Reason || actual.GroupID != original.GroupID || len(actual.DependsOn) != len(original.DependsOn) {
		return false
	}
	for i := range actual.DependsOn {
		if actual.DependsOn[i] != original.DependsOn[i] {
			return false
		}
	}
	if actual.Fingerprint == original.Fingerprint {
		return true
	}
	return original.Kind == plans.KindMkdir && update.DirectoryStatus == "created" && actual.Fingerprint == update.DirectoryFingerprint
}

func decodeStrictJSON(data []byte, target any) error {
	if err := validateUniqueJSONKeys(data); err != nil {
		return err
	}
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(target); err != nil {
		return err
	}
	if err := decoder.Decode(new(any)); !errors.Is(err, io.EOF) {
		return fmt.Errorf("trailing JSON data")
	}
	return nil
}

func readJSONFile[T any](root, rel string) (T, error) {
	var value T
	_, mode, err := secureSnapshot(root, rel, false, nil)
	if err != nil {
		return value, err
	}
	if !mode.IsRegular() {
		return value, txError("malformed_journal", fmt.Sprintf("journal path %q is not a regular file", rel))
	}
	data, err := secureReadFile(root, rel)
	if err != nil {
		return value, err
	}
	if err := validateUniqueJSONKeys(data); err != nil {
		return value, err
	}
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&value); err != nil {
		return value, err
	}
	if err := decoder.Decode(new(any)); !errors.Is(err, io.EOF) {
		return value, txError("malformed_journal", fmt.Sprintf("journal file %q contains trailing data", rel))
	}
	return value, nil
}

func validateUniqueJSONKeys(data []byte) error {
	if !utf8.Valid(data) {
		return fmt.Errorf("JSON is not valid UTF-8")
	}
	decoder := json.NewDecoder(bytes.NewReader(data))
	if err := walkJSONValue(decoder, 0); err != nil {
		return err
	}
	if _, err := decoder.Token(); !errors.Is(err, io.EOF) {
		if err == nil {
			return fmt.Errorf("trailing JSON data")
		}
		return err
	}
	return nil
}

func walkJSONValue(decoder *json.Decoder, depth int) error {
	if depth > 64 {
		return fmt.Errorf("JSON nesting is too deep")
	}
	token, err := decoder.Token()
	if err != nil {
		return err
	}
	delimiter, isContainer := token.(json.Delim)
	if !isContainer {
		return nil
	}
	switch delimiter {
	case '{':
		seen := make(map[string]struct{})
		for decoder.More() {
			key, err := decoder.Token()
			if err != nil {
				return err
			}
			name, ok := key.(string)
			if !ok {
				return fmt.Errorf("JSON object key is not a string")
			}
			if _, ok := seen[name]; ok {
				return fmt.Errorf("duplicate JSON object key %q", name)
			}
			seen[name] = struct{}{}
			if err := walkJSONValue(decoder, depth+1); err != nil {
				return err
			}
		}
	case '[':
		for decoder.More() {
			if err := walkJSONValue(decoder, depth+1); err != nil {
				return err
			}
		}
	default:
		return fmt.Errorf("unexpected JSON delimiter %q", delimiter)
	}
	_, err = decoder.Token()
	return err
}

func validateJournal(j *journal, root, dirID string) error {
	if j.Version != journalVersion {
		return txError("journal_version", fmt.Sprintf("transaction %q uses unsupported journal version %d", dirID, j.Version))
	}
	if j.Root != root || j.Record.Root != root || j.Record.ID != dirID || !validID(j.Record.ID) {
		return txError("malformed_journal", fmt.Sprintf("transaction %q has inconsistent root or identifier data", dirID))
	}
	switch j.State {
	case StatusPrepared, StatusStaging, StatusPlacing, StatusCommitted, StatusRollingBack, StatusRecovered, StatusRolledBack, StatusNeedsAttention:
	default:
		return txError("malformed_journal", fmt.Sprintf("transaction %q has an invalid state", dirID))
	}
	if j.Record.Status != j.State {
		return txError("malformed_journal", fmt.Sprintf("transaction %q record status does not match journal state", dirID))
	}
	if len(j.Operations) != len(j.Record.Operations) {
		return txError("malformed_journal", fmt.Sprintf("transaction %q has inconsistent operation data", dirID))
	}
	seen := map[string]bool{}
	for i := range j.Operations {
		op := j.Operations[i].Operation
		if op.ID == "" || seen[op.ID] || j.Record.Operations[i].ID != op.ID {
			return txError("malformed_journal", fmt.Sprintf("transaction %q has an invalid operation identifier", dirID))
		}
		seen[op.ID] = true
		switch op.Kind {
		case plans.KindMove, "rename", "dedupe":
			switch j.Operations[i].MoveStatus {
			case "pending", "staging", "staged", "placing", "placed", "rollback_to_stage", "restoring", "restored":
			default:
				return txError("malformed_journal", fmt.Sprintf("transaction %q has invalid move progress", dirID))
			}
			if err := validateOperationPath(op.Source, true); err != nil {
				return txErrorCause("malformed_journal", fmt.Sprintf("transaction %q has an invalid source path", dirID), err)
			}
			if err := validateOperationPath(op.Destination, true); err != nil {
				return txErrorCause("malformed_journal", fmt.Sprintf("transaction %q has an invalid destination path", dirID), err)
			}
		case plans.KindMkdir, "rmdir":
			switch j.Operations[i].DirectoryStatus {
			case "pending", "creating", "created", "removing", "removed", "restoring", "restored", "removing_created", "removed_created":
			default:
				return txError("malformed_journal", fmt.Sprintf("transaction %q has invalid directory progress", dirID))
			}
			if err := validateOperationPath(op.Destination, true); err != nil {
				return txErrorCause("malformed_journal", fmt.Sprintf("transaction %q has an invalid directory path", dirID), err)
			}
		default:
			return txError("malformed_journal", fmt.Sprintf("transaction %q contains unsupported operation kind %q", dirID, op.Kind))
		}
		if j.Operations[i].StagePath != "" {
			if err := plans.ValidateRelative(j.Operations[i].StagePath); err != nil || !strings.HasPrefix(j.Operations[i].StagePath, ".sorta/transactions/"+dirID+"/staging/") {
				return txError("malformed_journal", fmt.Sprintf("transaction %q has an invalid staging path", dirID))
			}
		}
	}
	if j.ParentFingerprints == nil {
		return txError("malformed_journal", fmt.Sprintf("transaction %q has no parent identity map", dirID))
	}
	for name := range j.ParentFingerprints {
		if name != "" {
			if err := plans.ValidateRelative(name); err != nil {
				return txError("malformed_journal", fmt.Sprintf("transaction %q has an invalid parent path", dirID))
			}
		}
	}
	return nil
}

func readAllJournals(root string) ([]*journal, error) {
	rootFP, err := plans.Snapshot(root, false)
	if err != nil {
		return nil, err
	}
	_, baseMode, err := secureSnapshot(root, ".sorta", false, nil)
	if errors.Is(err, os.ErrNotExist) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	if !baseMode.IsDir() {
		return nil, txError("malformed_journal", "root .sorta storage path is not a real directory")
	}
	_, txMode, err := secureSnapshot(root, ".sorta/transactions", false, nil)
	if errors.Is(err, os.ErrNotExist) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	if !txMode.IsDir() {
		return nil, txError("malformed_journal", "root transaction storage path is not a real directory")
	}
	entries, err := secureReadDir(root, ".sorta/transactions")
	if err != nil {
		return nil, err
	}
	journals := make([]*journal, 0, len(entries))
	for _, entry := range entries {
		if !entry.IsDir() {
			return nil, txError("malformed_journal", fmt.Sprintf("invalid entry %q in transaction storage", entry.Name()))
		}
		if !validID(entry.Name()) {
			if _, err := time.Parse("20060102T150405.000000000Z", entry.Name()); err == nil {
				path := filepath.Join(root, filepath.FromSlash(".sorta/transactions/"+entry.Name()))
				return nil, &plans.Error{
					Code:           "legacy_recovery_required",
					Message:        fmt.Sprintf("legacy transaction data may need recovery at %s; inspect it and restore staged files before continuing", path),
					RecoveryAction: fmt.Sprintf("Inspect %s and manually restore files to their original paths", path),
				}
			}
			return nil, txError("malformed_journal", fmt.Sprintf("invalid entry %q in transaction storage", entry.Name()))
		}
		orphan, err := isPreManifestOrphan(root, entry.Name())
		if err != nil {
			return nil, err
		}
		if orphan {
			continue
		}
		j, err := readJournal(root, entry.Name())
		if err != nil {
			return nil, err
		}
		if !rootIdentityEqual(j.RootFingerprint, rootFP) {
			return nil, txError("root_changed", fmt.Sprintf("transaction %q belongs to a different root identity", entry.Name()))
		}
		journals = append(journals, j)
	}
	sort.Slice(journals, func(i, k int) bool {
		if journals[i].Record.CreatedAt.Equal(journals[k].Record.CreatedAt) {
			return journals[i].Record.ID > journals[k].Record.ID
		}
		return journals[i].Record.CreatedAt.After(journals[k].Record.CreatedAt)
	})
	return journals, nil
}

// prepareStorage creates the transaction directory before its first manifest
// write. A crash in that narrow window leaves an empty directory; a crash while
// atomically writing the first manifest can leave only its private temp file.
// Both are safe to ignore because no staging directory or file mutation exists.
func isPreManifestOrphan(root, id string) (bool, error) {
	dir := ".sorta/transactions/" + id
	entries, err := secureReadDir(root, dir)
	if err != nil {
		return false, err
	}
	if len(entries) == 0 {
		return true, nil
	}
	for _, entry := range entries {
		name := entry.Name()
		if entry.IsDir() || !strings.HasPrefix(name, ".journal-") || !strings.HasSuffix(name, ".tmp") {
			return false, nil
		}
		tempID := strings.TrimSuffix(strings.TrimPrefix(name, ".journal-"), ".tmp")
		if !validID(tempID) {
			return false, nil
		}
		_, mode, err := secureSnapshot(root, dir+"/"+name, false, nil)
		if err != nil {
			return false, err
		}
		if !mode.IsRegular() {
			return false, txError("malformed_journal", "pre-manifest journal temporary is not a regular file")
		}
	}
	return true, nil
}

func checkLegacyTransactions(root string) error {
	const rel = ".sorta/legacy-transactions"
	path := filepath.Join(root, filepath.FromSlash(rel))
	_, mode, err := secureSnapshot(root, rel, false, nil)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return &plans.Error{
			Code:           "legacy_recovery_required",
			Message:        fmt.Sprintf("legacy transaction storage at %s cannot be inspected safely: %v", path, err),
			RecoveryAction: fmt.Sprintf("Inspect %s and manually restore any staged files", path),
		}
	}
	if !mode.IsDir() {
		return &plans.Error{
			Code:           "legacy_recovery_required",
			Message:        fmt.Sprintf("legacy transaction storage at %s is not a directory", path),
			RecoveryAction: fmt.Sprintf("Inspect %s and manually restore any staged files", path),
		}
	}
	entries, err := secureReadDir(root, rel)
	if err != nil {
		return &plans.Error{
			Code:           "legacy_recovery_required",
			Message:        fmt.Sprintf("legacy transaction storage at %s cannot be read: %v", path, err),
			RecoveryAction: fmt.Sprintf("Inspect %s and manually restore any staged files", path),
		}
	}
	if len(entries) == 0 {
		return nil
	}
	paths := make([]string, 0, len(entries))
	for _, entry := range entries {
		paths = append(paths, filepath.Join(path, entry.Name()))
	}
	sort.Strings(paths)
	return &plans.Error{
		Code:           "legacy_recovery_required",
		Message:        fmt.Sprintf("legacy transaction data remains at %s; inspect and restore staged files before starting another transaction", strings.Join(paths, ", ")),
		RecoveryAction: fmt.Sprintf("Inspect %s and manually restore staged files to their original paths", strings.Join(paths, ", ")),
	}
}
