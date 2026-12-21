package protocol

import (
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/electr1fy0/sorta/internal/plans"
	"github.com/electr1fy0/sorta/internal/service"
	"github.com/electr1fy0/sorta/internal/transactions"
	"github.com/electr1fy0/sorta/templates"
)

func TestCompactSelectionExpandsAuthoritativeIDsAndRejectsForgery(t *testing.T) {
	data := t.TempDir()
	t.Setenv("HOME", data)
	t.Setenv("SORTA_DIR", data)
	t.Setenv("XDG_CONFIG_HOME", data)
	root := t.TempDir()
	for _, name := range []string{"a.txt", "b.txt"} {
		if err := os.WriteFile(filepath.Join(root, name), []byte(name), 0600); err != nil {
			t.Fatal(err)
		}
	}
	svc := service.New(service.Options{DataDir: data})
	plan, err := svc.Plan(context.Background(), service.Request{Root: root, Mode: "rules", ConfigText: "rules:\n  - folder: Documents\n    keywords: [.txt]\n"}, nil)
	if err != nil {
		t.Fatal(err)
	}
	all, err := expandSelection(svc, plan.ID, selection{All: true})
	if err != nil || len(all) != len(plan.Operations) {
		t.Fatalf("wrong all selection: %v %v", all, err)
	}
	for _, bad := range []selection{{}, {All: true, Include: []string{}}, {All: true, Exclude: []string{"forged"}}, {All: true, Exclude: []string{all[0], all[0]}}, {Include: all, Exclude: []string{all[0]}}} {
		if _, err := expandSelection(svc, plan.ID, bad); err == nil {
			t.Fatalf("invalid selection accepted: %+v", bad)
		}
	}
	partial, err := expandSelection(svc, plan.ID, selection{All: true, Exclude: []string{all[len(all)-1]}})
	if err != nil || len(partial) != len(all)-1 {
		t.Fatal(partial, err)
	}
}

func TestPlanAndHistoryResponsesAreBoundedWithoutLosingCounts(t *testing.T) {
	plan := plans.Plan{ID: "large", Operations: make([]plans.Operation, 100000)}
	for i := range plan.Operations {
		plan.Operations[i] = plans.Operation{ID: "operation", Size: 3}
	}
	members := make([]string, 100000)
	for i := range members {
		members[i] = "folder/member.txt"
	}
	plan.DuplicateGroups = []plans.DuplicateGroup{{ID: "group", Keeper: members[0], Members: members, Fingerprints: map[string]plans.Fingerprint{"private": {SHA256: "internal"}}}}
	page := pagePlan(plan)
	encoded, err := json.Marshal(page)
	if err != nil {
		t.Fatal(err)
	}
	if len(encoded) > MaxFrameBytes || page.OperationCount != 100000 || page.TotalBytes != 300000 || len(page.Operations) != 100 || page.DuplicateGroups[0].MemberCount != 100000 || len(page.DuplicateGroups[0].Members) != 100 {
		t.Fatalf("unbounded plan page: %d bytes %+v", len(encoded), page)
	}
	if strings.Contains(string(encoded), "internal") {
		t.Fatal("internal fingerprint map escaped the plan summary")
	}
	var records []transactions.Record
	for i := 0; i < 70; i++ {
		records = append(records, transactions.Record{ID: "transaction", Root: "/fixture", CreatedAt: time.Now(), Operations: plan.Operations})
	}
	history, err := pageRecords(records, 25, 25)
	if err != nil {
		t.Fatal(err)
	}
	encoded, err = json.Marshal(history)
	if err != nil {
		t.Fatal(err)
	}
	if len(encoded) > MaxFrameBytes {
		t.Fatalf("unbounded history: %d", len(encoded))
	}
	var decoded struct {
		Transactions []struct {
			OperationCount int               `json:"operation_count"`
			Operations     []plans.Operation `json:"operations"`
		}
		NextCursor int `json:"next_cursor"`
		Total      int `json:"total"`
	}
	if err := json.Unmarshal(encoded, &decoded); err != nil {
		t.Fatal(err)
	}
	if decoded.Total != 70 || decoded.NextCursor != 50 || len(decoded.Transactions) != 25 || decoded.Transactions[0].OperationCount != 100000 || len(decoded.Transactions[0].Operations) != 0 {
		t.Fatalf("incorrect history page: %+v", decoded)
	}
	for _, cursor := range []int{-1, 71} {
		if _, err := pageRecords(records, cursor, 25); err == nil {
			t.Fatalf("bad cursor accepted: %d", cursor)
		}
	}
}

func TestServiceHandlerRejectsUntrustedMutations(t *testing.T) {
	svc := service.New(service.Options{DataDir: t.TempDir()})
	handler := ServiceHandler(svc)
	for _, scenario := range []struct{ method, params string }{{"apply", `{"plan_id":"unknown","selection":{"include":[]}}`}, {"plan", `{"root":"/tmp","mode":"rules","unexpected":true}`}, {"operations", `{"plan_id":"unknown","cursor":-1}`}, {"history", `{}`}, {"save_config", `null`}, {"shell", `{"command":"rm -rf /"}`}} {
		t.Run(scenario.method, func(t *testing.T) {
			if _, err := handler(context.Background(), scenario.method, json.RawMessage(scenario.params), nil); err == nil {
				t.Fatal("untrusted request accepted")
			}
		})
	}
}

func TestHistoryAdvertisesOnlyLatestEligibleUndoAcrossPages(t *testing.T) {
	records := []transactions.Record{{ID: "undo-newest", Status: "committed", UndoOf: "newest"}, {ID: "newest", Status: "committed"}, {ID: "previous", Status: "committed"}, {ID: "oldest", Status: "committed"}}
	value, err := pageRecords(records, 0, 25)
	if err != nil {
		t.Fatal(err)
	}
	encoded, _ := json.Marshal(value)
	var result struct {
		Transactions []struct {
			ID       string `json:"id"`
			CanUndo  bool   `json:"can_undo"`
			IsUndone bool   `json:"is_undone"`
		}
	}
	if err := json.Unmarshal(encoded, &result); err != nil {
		t.Fatal(err)
	}
	for _, record := range result.Transactions {
		if record.CanUndo != (record.ID == "previous") {
			t.Fatalf("wrong undo eligibility: %+v", record)
		}
		if record.ID == "newest" && !record.IsUndone {
			t.Fatal("undone transaction lacks marker")
		}
	}
}

func TestDefaultConfigIsIndependentOfFolderAndGlobalFiles(t *testing.T) {
	global := filepath.Join(t.TempDir(), "config")
	if err := os.WriteFile(global, []byte("invalid rule"), 0600); err != nil {
		t.Fatal(err)
	}
	handle := ServiceHandler(service.New(service.Options{DataDir: t.TempDir(), GlobalConfigPath: global}))
	result, err := handle(context.Background(), "default_config", json.RawMessage("{}"), nil)
	if err != nil {
		t.Fatal(err)
	}
	doc := result.(service.ConfigDocument)
	if doc.Text != templates.DefaultConfig || doc.Path != "" || doc.Revision == "" {
		t.Fatal("expected built-in rules")
	}
	if _, err := handle(context.Background(), "default_config", json.RawMessage(`{"path":"elsewhere"}`), nil); err == nil {
		t.Fatal("unexpected override accepted")
	}
}
