package transactions

import (
	"fmt"
	"os"

	"github.com/electr1fy0/sorta/internal/plans"
)

func rollbackJournal(j *journal) error {
	j.State = StatusRollingBack
	j.Record.Status = StatusRollingBack
	if err := writeJournal(j); err != nil {
		return err
	}
	if err := restoreRemovedDirectories(j); err != nil {
		return err
	}
	if err := movePlacedFilesToStage(j); err != nil {
		return err
	}
	if err := restoreStagedFiles(j); err != nil {
		return err
	}
	if err := removeCreatedDirectories(j); err != nil {
		return err
	}
	return nil
}

func restoreRemovedDirectories(j *journal) error {
	root := j.Root
	dirs := sortDirectoriesByDepth(journalOperations(j), "rmdir", false)
	for _, op := range dirs {
		index := journalIndex(j, op.ID)
		jo := &j.Operations[index]
		switch jo.DirectoryStatus {
		case "pending":
			continue
		case "removing":
			exists, _, err := securePathExists(root, op.Destination, j.ParentFingerprints)
			if err != nil {
				return err
			}
			if exists {
				if err := verifyExpectedDirectory(root, op.Destination, jo.DirectoryFingerprint); err != nil {
					return err
				}
				continue
			}
		case "removed":
			exists, _, err := securePathExists(root, op.Destination, j.ParentFingerprints)
			if err != nil {
				return err
			}
			if exists {
				return txError("recovery_conflict", fmt.Sprintf("directory %q was occupied after it was removed", op.Destination))
			}
		case "restoring":
			exists, _, err := securePathExists(root, op.Destination, j.ParentFingerprints)
			if err != nil {
				return err
			}
			if exists {
				return txError("recovery_ambiguous", fmt.Sprintf("cannot prove who created directory %q after a recovery interruption", op.Destination))
			}
		case "restored":
			if err := verifyExpectedDirectory(root, op.Destination, jo.DirectoryFingerprint); err != nil {
				return err
			}
			continue
		default:
			return txError("malformed_journal", fmt.Sprintf("directory %q has an invalid recovery state", op.Destination))
		}
		jo.DirectoryStatus = "restoring"
		markJournalOperation(j, index)
		if err := writeJournal(j); err != nil {
			return err
		}
		fp, err := secureMkdir(root, op.Destination, os.FileMode(jo.DirectoryMode), j.ParentFingerprints)
		if err != nil {
			return txErrorCause("recovery_failed", fmt.Sprintf("could not restore directory %q", op.Destination), err)
		}
		jo.DirectoryFingerprint = fp
		jo.DirectoryStatus = "restored"
		setJournalParent(j, op.Destination, fp)
		updateRecordOperation(j, op.ID, jo.Operation)
		markJournalOperation(j, index)
		if err := writeJournal(j); err != nil {
			return err
		}
	}
	return nil
}

func movePlacedFilesToStage(j *journal) error {
	root := j.Root
	for _, index := range moveOperationIndexes(j) {
		jo := &j.Operations[index]
		op := jo.Operation
		stageExists, stageMatches, err := pathMatchesExpected(root, jo.StagePath, op.Fingerprint, j.ParentFingerprints)
		if err != nil {
			return err
		}
		if stageExists && !stageMatches {
			return txError("recovery_conflict", fmt.Sprintf("staging path for operation %q has been changed", op.ID))
		}
		if stageMatches {
			// The Linux no-replace fallback links the new name before unlinking
			// the old one. If the process stops in that window, the durable
			// placing intent plus identical inode at both names proves the extra
			// destination link is our interrupted move. Remove only that link.
			if jo.MoveStatus == "placing" || jo.MoveStatus == "rollback_to_stage" {
				destExists, destMatches, err := pathMatchesExpected(root, op.Destination, op.Fingerprint, j.ParentFingerprints)
				if err != nil {
					return err
				}
				if destExists && destMatches {
					stageFP, _, stageErr := secureSnapshot(root, jo.StagePath, op.Fingerprint.SHA256 != "", j.ParentFingerprints)
					destFP, _, destErr := secureSnapshot(root, op.Destination, op.Fingerprint.SHA256 != "", j.ParentFingerprints)
					if stageErr != nil {
						return stageErr
					}
					if destErr != nil {
						return destErr
					}
					if sameObject(stageFP, destFP) {
						if err := secureRemoveFile(root, op.Destination, op.Fingerprint, j.ParentFingerprints); err != nil {
							return txErrorCause("recovery_conflict", fmt.Sprintf("could not remove duplicate destination link for operation %q", op.ID), err)
						}
						if err := secureSyncParent(root, op.Destination, j.ParentFingerprints); err != nil {
							return err
						}
					}
				}
			}
			continue
		}
		status := jo.MoveStatus
		if status != "placing" && status != "placed" && status != "rollback_to_stage" {
			continue
		}
		destExists, destMatches, err := pathMatchesExpected(root, op.Destination, op.Fingerprint, j.ParentFingerprints)
		if err != nil {
			return err
		}
		if !destExists || !destMatches {
			if status == "placing" {
				sourceExists, sourceMatches, sourceErr := pathMatchesExpected(root, op.Source, op.Fingerprint, j.ParentFingerprints)
				if sourceErr != nil {
					return sourceErr
				}
				if sourceExists && sourceMatches {
					continue
				}
			}
			return txError("recovery_conflict", fmt.Sprintf("cannot locate the recorded file for operation %q at its staging or destination path", op.ID))
		}
		jo.MoveStatus = "rollback_to_stage"
		markJournalOperation(j, index)
		if err := writeJournal(j); err != nil {
			return err
		}
		if err := hitFailpoint(j, "before_rollback_to_stage"); err != nil {
			return err
		}
		if err := secureRename(root, op.Destination, jo.StagePath, j.ParentFingerprints, op.Fingerprint); err != nil {
			return txErrorCause("recovery_conflict", fmt.Sprintf("could not stage file from %q during rollback", op.Destination), err)
		}
		if err := hitFailpoint(j, "after_rollback_to_stage"); err != nil {
			return err
		}
		if err := secureSyncParent(root, op.Destination, j.ParentFingerprints); err != nil {
			return err
		}
		if err := secureSyncParent(root, jo.StagePath, j.ParentFingerprints); err != nil {
			return err
		}
		jo.MoveStatus = "staged"
		markJournalOperation(j, index)
		if err := writeJournal(j); err != nil {
			return err
		}
	}
	return nil
}

func restoreStagedFiles(j *journal) error {
	root := j.Root
	for _, index := range moveOperationIndexes(j) {
		jo := &j.Operations[index]
		op := jo.Operation
		stageExists, stageMatches, err := pathMatchesExpected(root, jo.StagePath, op.Fingerprint, j.ParentFingerprints)
		if err != nil {
			return err
		}
		sourceExists, sourceMatches, err := pathMatchesExpected(root, op.Source, op.Fingerprint, j.ParentFingerprints)
		if err != nil {
			return err
		}
		if sourceExists && sourceMatches {
			if stageExists && stageMatches {
				if jo.MoveStatus != "staging" && jo.MoveStatus != "restoring" {
					return txError("recovery_ambiguous", fmt.Sprintf("source and staging paths both contain the recorded file for operation %q", op.ID))
				}
				if err := secureRemoveFile(root, jo.StagePath, op.Fingerprint, j.ParentFingerprints); err != nil {
					return txErrorCause("recovery_failed", fmt.Sprintf("could not remove redundant staging link for %q", op.Source), err)
				}
			}
			if stageExists && !stageMatches {
				return txError("recovery_conflict", fmt.Sprintf("staging path for operation %q has been changed", op.ID))
			}
			jo.MoveStatus = "restored"
			markJournalOperation(j, index)
			if err := writeJournal(j); err != nil {
				return err
			}
			continue
		}
		if !stageExists || !stageMatches {
			return txError("recovery_conflict", fmt.Sprintf("file for operation %q is missing from both source and staging paths", op.ID))
		}
		if exists, _, err := securePathExists(root, op.Source, j.ParentFingerprints); err != nil {
			return err
		} else if exists {
			return txError("recovery_conflict", fmt.Sprintf("original path %q is occupied by another file", op.Source))
		}
		jo.MoveStatus = "restoring"
		markJournalOperation(j, index)
		if err := writeJournal(j); err != nil {
			return err
		}
		if err := hitFailpoint(j, "before_restore_source"); err != nil {
			return err
		}
		if err := secureRename(root, jo.StagePath, op.Source, j.ParentFingerprints, op.Fingerprint); err != nil {
			return txErrorCause("recovery_conflict", fmt.Sprintf("could not restore original path %q", op.Source), err)
		}
		if err := hitFailpoint(j, "after_restore_source"); err != nil {
			return err
		}
		if err := secureSyncParent(root, jo.StagePath, j.ParentFingerprints); err != nil {
			return err
		}
		if err := secureSyncParent(root, op.Source, j.ParentFingerprints); err != nil {
			return err
		}
		if err := verifyExpectedFile(root, op.Source, op.Fingerprint); err != nil {
			return err
		}
		jo.MoveStatus = "restored"
		markJournalOperation(j, index)
		if err := writeJournal(j); err != nil {
			return err
		}
	}
	return nil
}

func removeCreatedDirectories(j *journal) error {
	root := j.Root
	dirs := sortDirectoriesByDepth(journalOperations(j), plans.KindMkdir, true)
	for _, op := range dirs {
		index := journalIndex(j, op.ID)
		jo := &j.Operations[index]
		switch jo.DirectoryStatus {
		case "pending":
			continue
		case "creating":
			exists, _, err := securePathExists(root, op.Destination, j.ParentFingerprints)
			if err != nil {
				return err
			}
			if exists {
				return txError("recovery_ambiguous", fmt.Sprintf("cannot prove who created directory %q after a recovery interruption", op.Destination))
			}
			continue
		case "created":
			if err := verifyExpectedDirectory(root, op.Destination, jo.DirectoryFingerprint); err != nil {
				return err
			}
			empty, err := secureDirectoryEmpty(root, op.Destination, jo.DirectoryFingerprint, j.ParentFingerprints)
			if err != nil {
				return err
			}
			if !empty {
				return txError("recovery_conflict", fmt.Sprintf("created directory %q is no longer empty", op.Destination))
			}
			jo.DirectoryStatus = "removing_created"
			markJournalOperation(j, index)
			if err := writeJournal(j); err != nil {
				return err
			}
			if err := hitFailpoint(j, "before_remove_created_dir"); err != nil {
				return err
			}
			if err := secureRmdir(root, op.Destination, jo.DirectoryFingerprint, j.ParentFingerprints); err != nil {
				return txErrorCause("recovery_failed", fmt.Sprintf("could not remove created directory %q", op.Destination), err)
			}
			jo.DirectoryStatus = "removed_created"
			markJournalOperation(j, index)
			if err := writeJournal(j); err != nil {
				return err
			}
		case "removing_created":
			exists, _, err := securePathExists(root, op.Destination, j.ParentFingerprints)
			if err != nil {
				return err
			}
			if !exists {
				jo.DirectoryStatus = "removed_created"
				markJournalOperation(j, index)
				if err := writeJournal(j); err != nil {
					return err
				}
				continue
			}
			if err := verifyExpectedDirectory(root, op.Destination, jo.DirectoryFingerprint); err != nil {
				return err
			}
			empty, err := secureDirectoryEmpty(root, op.Destination, jo.DirectoryFingerprint, j.ParentFingerprints)
			if err != nil {
				return err
			}
			if !empty {
				return txError("recovery_conflict", fmt.Sprintf("created directory %q is no longer empty", op.Destination))
			}
			if err := secureRmdir(root, op.Destination, jo.DirectoryFingerprint, j.ParentFingerprints); err != nil {
				return err
			}
			jo.DirectoryStatus = "removed_created"
			markJournalOperation(j, index)
			if err := writeJournal(j); err != nil {
				return err
			}
		case "removed_created":
			if exists, _, err := securePathExists(root, op.Destination, j.ParentFingerprints); err != nil {
				return err
			} else if exists {
				return txError("recovery_conflict", fmt.Sprintf("removed directory path %q was reoccupied", op.Destination))
			}
		default:
			return txError("malformed_journal", fmt.Sprintf("directory %q has an invalid recovery state", op.Destination))
		}
	}
	return nil
}

func pathMatchesExpected(root, rel string, expected plans.Fingerprint, parents map[string]plans.Fingerprint) (exists, matches bool, err error) {
	exists, _, err = securePathExists(root, rel, parents)
	if err != nil || !exists {
		return exists, false, err
	}
	actual, mode, err := secureSnapshot(root, rel, expected.SHA256 != "", parents)
	if err != nil {
		return true, false, err
	}
	if !mode.IsRegular() {
		return true, false, nil
	}
	return true, equalFingerprint(expected, actual, expected.SHA256 != ""), nil
}
