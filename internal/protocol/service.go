package protocol

import (
	"context"
	"encoding/json"

	"github.com/electr1fy0/sorta/internal/plans"
	"github.com/electr1fy0/sorta/internal/service"
	"github.com/electr1fy0/sorta/internal/transactions"
	"github.com/electr1fy0/sorta/templates"
)

type selection struct {
	Include []string `json:"include,omitempty"`
	All     bool     `json:"all,omitempty"`
	Exclude []string `json:"exclude,omitempty"`
}

type selectionRequest struct {
	PlanID         string    `json:"plan_id"`
	Selection      selection `json:"selection"`
	IdempotencyKey string    `json:"idempotency_key,omitempty"`
}

type rootRequest struct {
	Root          string `json:"root"`
	TransactionID string `json:"transaction_id,omitempty"`
	Cursor        int    `json:"cursor,omitempty"`
	Limit         int    `json:"limit,omitempty"`
}

// ServiceHandler adapts the stable transport to the shared application layer.
func ServiceHandler(s *service.Service) Handler {
	return func(ctx context.Context, method string, params json.RawMessage, sink func(plans.Progress)) (any, error) {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		switch method {
		case "plan":
			var request service.Request
			if err := Decode(params, &request); err != nil {
				return nil, err
			}
			var supplied map[string]json.RawMessage
			_ = json.Unmarshal(params, &supplied)
			if _, present := supplied["recurse_level"]; present {
				request.RecurseLevelSet = true
			}
			plan, err := s.Plan(ctx, request, sink)
			if err != nil {
				return nil, err
			}
			return pagePlan(plan), nil
		case "operations":
			var request struct {
				PlanID string `json:"plan_id"`
				Cursor int    `json:"cursor"`
				Limit  int    `json:"limit"`
			}
			if err := Decode(params, &request); err != nil {
				return nil, err
			}
			return s.Operations(request.PlanID, request.Cursor, request.Limit)
		case "duplicate_groups", "duplicate_members":
			var request struct {
				PlanID  string `json:"plan_id"`
				GroupID string `json:"group_id,omitempty"`
				Cursor  int    `json:"cursor,omitempty"`
				Limit   int    `json:"limit,omitempty"`
			}
			if err := Decode(params, &request); err != nil {
				return nil, err
			}
			plan, err := s.GetPlan(request.PlanID)
			if err != nil {
				return nil, err
			}
			if method == "duplicate_groups" {
				start, end, err := pageBounds(len(plan.DuplicateGroups), request.Cursor, request.Limit, 25)
				if err != nil {
					return nil, err
				}
				groups := make([]groupSummary, 0, end-start)
				for _, group := range plan.DuplicateGroups[start:end] {
					groups = append(groups, summarizeGroup(group))
				}
				return map[string]any{"groups": groups, "next_cursor": end, "total": len(plan.DuplicateGroups)}, nil
			}
			for _, group := range plan.DuplicateGroups {
				if group.ID == request.GroupID {
					start, end, err := pageBounds(len(group.Members), request.Cursor, request.Limit, 100)
					if err != nil {
						return nil, err
					}
					return map[string]any{"members": group.Members[start:end], "keeper": group.Keeper, "next_cursor": end, "total": len(group.Members)}, nil
				}
			}
			return nil, &plans.Error{Code: "duplicate_group_not_found", Message: "Duplicate group is not part of this plan"}
		case "validate", "apply":
			var request selectionRequest
			if err := Decode(params, &request); err != nil {
				return nil, err
			}
			if request.PlanID == "" {
				return nil, invalid("plan_id is required")
			}
			ids, err := expandSelection(s, request.PlanID, request.Selection)
			if err != nil {
				return nil, err
			}
			if method == "validate" {
				operations, err := s.Validate(ctx, request.PlanID, ids)
				return map[string]any{"valid": err == nil, "operation_count": len(operations)}, err
			}
			if request.IdempotencyKey == "" || len(request.IdempotencyKey) > 128 {
				return nil, invalid("An idempotency_key of 1–128 bytes is required")
			}
			record, err := s.Apply(ctx, request.PlanID, ids, request.IdempotencyKey, sink)
			if err != nil {
				return nil, err
			}
			return summarizeRecord(record), nil
		case "history", "undo_plan", "inspect", "recover", "transaction_operations":
			var request rootRequest
			if err := Decode(params, &request); err != nil {
				return nil, err
			}
			if request.Root == "" {
				return nil, invalid("root is required")
			}
			switch method {
			case "history":
				records, err := s.History(ctx, request.Root)
				if err != nil {
					return nil, err
				}
				return pageRecords(records, request.Cursor, request.Limit)
			case "transaction_operations":
				records, err := s.History(ctx, request.Root)
				if err != nil {
					return nil, err
				}
				for _, record := range records {
					if record.ID == request.TransactionID {
						start, end, err := pageBounds(len(record.Operations), request.Cursor, request.Limit, 100)
						if err != nil {
							return nil, err
						}
						return service.OperationPage{Operations: record.Operations[start:end], NextCursor: end, Total: len(record.Operations)}, nil
					}
				}
				return nil, &plans.Error{Code: "transaction_not_found", Message: "Transaction was not found"}
			case "undo_plan":
				plan, err := s.PlanUndo(ctx, request.Root, request.TransactionID)
				if err != nil {
					return nil, err
				}
				return pagePlan(plan), nil
			case "inspect":
				records, err := s.Inspect(ctx, request.Root)
				if err != nil {
					return nil, err
				}
				return pageRecords(records, request.Cursor, request.Limit)
			default:
				records, err := s.Recover(ctx, request.Root, sink)
				if err != nil {
					return nil, err
				}
				return pageRecords(records, request.Cursor, request.Limit)
			}
		case "auto_sort":
			var request service.Arrivals
			if err := Decode(params, &request); err != nil {
				return nil, err
			}
			moved, err := s.AutoSort(ctx, request)
			return map[string]int{"moved": moved}, err
		case "default_config":
			if err := Decode(params, &struct{}{}); err != nil {
				return nil, err
			}
			return s.ValidateConfig(ctx, templates.DefaultConfig)
		case "config", "save_config", "validate_config":
			var request struct {
				Root     string `json:"root,omitempty"`
				Path     string `json:"path,omitempty"`
				Text     string `json:"text,omitempty"`
				Revision string `json:"revision,omitempty"`
			}
			if err := Decode(params, &request); err != nil {
				return nil, err
			}
			switch method {
			case "config":
				return s.Config(ctx, request.Root, request.Path)
			case "save_config":
				return s.SaveConfig(ctx, request.Root, request.Path, request.Text, request.Revision)
			default:
				return s.ValidateConfig(ctx, request.Text)
			}
		default:
			return nil, unknown(method)
		}
	}
}

func expandSelection(s *service.Service, id string, chosen selection) ([]string, error) {
	if !chosen.All {
		if chosen.Include == nil || chosen.Exclude != nil {
			return nil, invalid("Provide selection.include or selection.all with optional exclusions")
		}
		return chosen.Include, nil
	}
	if chosen.Include != nil {
		return nil, invalid("selection.all cannot be combined with selection.include")
	}
	plan, err := s.GetPlan(id)
	if err != nil {
		return nil, err
	}
	excluded := make(map[string]bool, len(chosen.Exclude))
	known := make(map[string]bool, len(plan.Operations))
	for _, op := range plan.Operations {
		known[op.ID] = true
	}
	for _, op := range chosen.Exclude {
		if !known[op] || excluded[op] {
			return nil, invalid("Selection exclusion is unknown or duplicated")
		}
		excluded[op] = true
	}
	ids := make([]string, 0, len(plan.Operations)-len(excluded))
	for _, op := range plan.Operations {
		if !excluded[op.ID] {
			ids = append(ids, op.ID)
		}
	}
	return ids, nil
}

type recordSummary struct {
	transactions.Record
	OperationCount int  `json:"operation_count"`
	CanUndo        bool `json:"can_undo"`
	IsUndone       bool `json:"is_undone,omitempty"`
}

func summarizeRecord(record transactions.Record) recordSummary {
	total := len(record.Operations)
	record.Operations = []plans.Operation{}
	return recordSummary{Record: record, OperationCount: total, CanUndo: record.Status == "committed" && record.UndoOf == ""}
}

func pageBounds(total, cursor, limit, maximum int) (int, int, error) {
	if cursor < 0 || cursor > total {
		return 0, 0, invalid("Cursor is outside the result set")
	}
	if limit <= 0 {
		limit = maximum
	}
	if limit > maximum {
		limit = maximum
	}
	return cursor, min(total, cursor+limit), nil
}

func pageRecords(records []transactions.Record, cursor, limit int) (any, error) {
	start, end, err := pageBounds(len(records), cursor, limit, 25)
	if err != nil {
		return nil, err
	}
	result := make([]recordSummary, 0, end-start)
	undone := map[string]bool{}
	for _, record := range records {
		if record.Status == "committed" && record.UndoOf != "" {
			undone[record.UndoOf] = true
		}
	}
	latest := ""
	for _, record := range records {
		if record.Status == "committed" && record.UndoOf == "" && !undone[record.ID] {
			latest = record.ID
			break
		}
	}
	for _, record := range records[start:end] {
		summary := summarizeRecord(record)
		summary.IsUndone = undone[record.ID]
		summary.CanUndo = record.ID == latest && latest != ""
		result = append(result, summary)
	}
	return map[string]any{"transactions": result, "next_cursor": end, "total": len(records)}, nil
}

type planPage struct {
	plans.Plan
	OperationCount      int            `json:"operation_count"`
	NextCursor          int            `json:"next_cursor"`
	TotalBytes          int64          `json:"total_bytes"`
	DuplicateGroups     []groupSummary `json:"duplicate_groups,omitempty"`
	DuplicateGroupCount int            `json:"duplicate_group_count"`
}

type groupSummary struct {
	ID          string   `json:"id"`
	Keeper      string   `json:"keeper"`
	Members     []string `json:"members"`
	MemberCount int      `json:"member_count"`
	Size        int64    `json:"size"`
}

func summarizeGroup(group plans.DuplicateGroup) groupSummary {
	members := group.Members
	if len(members) > 100 {
		members = members[:100]
	}
	return groupSummary{ID: group.ID, Keeper: group.Keeper, Members: members, MemberCount: len(group.Members), Size: group.Size}
}

func pagePlan(plan plans.Plan) planPage {
	total := len(plan.Operations)
	var totalBytes int64
	for _, op := range plan.Operations {
		totalBytes += op.Size
	}
	next := total
	if total > 100 {
		plan.Operations = plan.Operations[:100]
		next = 100
	}
	groupCount := len(plan.DuplicateGroups)
	groups := make([]groupSummary, 0, min(groupCount, 25))
	for _, group := range plan.DuplicateGroups[:min(groupCount, 25)] {
		groups = append(groups, summarizeGroup(group))
	}
	plan.DuplicateGroups = nil
	return planPage{Plan: plan, OperationCount: total, NextCursor: next, TotalBytes: totalBytes, DuplicateGroups: groups, DuplicateGroupCount: groupCount}
}
