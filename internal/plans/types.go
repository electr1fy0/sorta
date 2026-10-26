// Package plans defines the concrete, reviewable file operations shared by the
// desktop service and the transaction engine.
package plans

import "time"

const (
	KindMove  = "move"
	KindMkdir = "mkdir"
)

// Fingerprint identifies a filesystem object and, when requested, its content.
// Device and Inode identify the object on supported Unix filesystems. SHA256 is
// empty for metadata-only snapshots and directories.
type Fingerprint struct {
	Device  uint64 `json:"device"`
	Inode   uint64 `json:"inode"`
	Size    int64  `json:"size"`
	ModTime int64  `json:"mod_time"`
	SHA256  string `json:"sha256,omitempty"`
}

// Operation is one explicitly reviewed filesystem mutation. Paths are
// relative to Plan.Root and use slash separators.
type Operation struct {
	ID          string      `json:"id"`
	Kind        string      `json:"kind"`
	Source      string      `json:"source,omitempty"`
	Destination string      `json:"destination,omitempty"`
	Size        int64       `json:"size,omitempty"`
	Fingerprint Fingerprint `json:"fingerprint"`
	Reason      string      `json:"reason,omitempty"`
	GroupID     string      `json:"group_id,omitempty"`
	DependsOn   []string    `json:"depends_on,omitempty"`
}

// DuplicateGroup describes identical files and the selected keeper candidate.
type DuplicateGroup struct {
	ID           string                 `json:"id"`
	Keeper       string                 `json:"keeper"`
	Members      []string               `json:"members"`
	Fingerprints map[string]Fingerprint `json:"fingerprints,omitempty"`
	Size         int64                  `json:"size"`
}

// Plan captures a concrete proposed set of operations against a root.
type Plan struct {
	ID              string           `json:"id"`
	Root            string           `json:"root"`
	Mode            string           `json:"mode"`
	RootFingerprint Fingerprint      `json:"root_fingerprint"`
	CreatedAt       time.Time        `json:"created_at"`
	Operations      []Operation      `json:"operations"`
	Warnings        []string         `json:"warnings,omitempty"`
	DuplicateGroups []DuplicateGroup `json:"duplicate_groups,omitempty"`
	Summary         string           `json:"summary,omitempty"`
	ContinuationID  string           `json:"continuation_id,omitempty"`
	Questions       []string         `json:"questions,omitempty"`
	UndoOf          string           `json:"undo_of,omitempty"`
}

// Progress is a typed progress update emitted by scans and transactions.
type Progress struct {
	Stage     string `json:"stage"`
	Completed int    `json:"completed,omitempty"`
	Total     int    `json:"total,omitempty"`
	FilesSeen int    `json:"files_seen,omitempty"`
	Message   string `json:"message,omitempty"`
}

// Error is an application error with a stable machine-readable code.
type Error struct {
	Code           string `json:"code"`
	Message        string `json:"message"`
	OperationID    string `json:"operation_id,omitempty"`
	RecoveryAction string `json:"recovery_action,omitempty"`
}

func (e *Error) Error() string {
	if e == nil {
		return ""
	}
	return e.Message
}
