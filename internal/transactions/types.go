// Package transactions provides durable, root-local file transactions.
package transactions

import (
	"time"

	"github.com/electr1fy0/sorta/internal/plans"
)

const (
	StatusPrepared       = "prepared"
	StatusStaging        = "staging"
	StatusPlacing        = "placing"
	StatusCommitted      = "committed"
	StatusRollingBack    = "rolling_back"
	StatusRecovered      = "recovered"
	StatusRolledBack     = "rolled_back"
	StatusNeedsAttention = "needs_attention"
)

// Record is the durable outcome for one transaction.
type Record struct {
	ID         string            `json:"id"`
	Root       string            `json:"root"`
	Status     string            `json:"status"`
	CreatedAt  time.Time         `json:"created_at"`
	Operations []plans.Operation `json:"operations"`
	UndoOf     string            `json:"undo_of,omitempty"`
	RequestKey string            `json:"request_key,omitempty"`
	Warnings   []string          `json:"warnings,omitempty"`
	PlanID     string            `json:"plan_id,omitempty"`
}

// Store owns the per-user mutation lock; transaction journals remain inside
// each selected root so staging and recovery stay on the same volume.
type Store struct {
	dataDir string
	fault   func(string) error
}
