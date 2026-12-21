package cmd

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"strings"

	"github.com/electr1fy0/sorta/internal/plans"
)

// A preview lives for one process. Compare a fresh plan to what was reviewed,
// excluding run-specific IDs and timestamps. Never accept operations from disk.
func reviewToken(plan plans.Plan) string {
	h := sha256.New()
	enc := json.NewEncoder(h)
	_ = enc.Encode([]string{"sorta-review-v1", plan.Root, plan.Mode, plan.UndoOf})
	_ = enc.Encode(plan.RootFingerprint)
	_ = enc.Encode(plan.Warnings)
	_ = enc.Encode(plan.DuplicateGroups)
	ids := make(map[string]int, len(plan.Operations))
	for i, op := range plan.Operations {
		ids[op.ID] = i + 1
	}
	groups := map[string]int{}
	for _, op := range plan.Operations {
		if plan.Mode == "duplicates" {
			base := ".sorta/holding/" + plan.ID
			if op.Destination == base || strings.HasPrefix(op.Destination, base+"/") {
				op.Destination = ".sorta/holding/{preview}" + strings.TrimPrefix(op.Destination, base)
			}
		}
		if strings.HasPrefix(op.GroupID, "c_") {
			if _, ok := groups[op.GroupID]; !ok {
				groups[op.GroupID] = len(groups) + 1
			}
			_ = enc.Encode(groups[op.GroupID])
			op.GroupID = ""
		}
		op.ID = ""
		for _, dep := range op.DependsOn {
			_ = enc.Encode(ids[dep])
		}
		op.DependsOn = nil
		_ = enc.Encode(op)
	}
	return hex.EncodeToString(h.Sum(nil))
}
