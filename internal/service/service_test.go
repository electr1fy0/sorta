package service

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"

	"github.com/electr1fy0/sorta/internal/llm"
	"github.com/electr1fy0/sorta/internal/plans"
	"github.com/electr1fy0/sorta/internal/transactions"
)

const catchAllConfig = "rules:\n  - folder: Sorted\n    catch_all: true\n"

type fakeClient struct {
	responses []string
	requests  []string
	err       error
}

func (f *fakeClient) Run(_ context.Context, request llm.Request) (string, error) {
	f.requests = append(f.requests, request.UserPrompt)
	if f.err != nil {
		return "", f.err
	}
	if len(f.responses) == 0 {
		return "", errors.New("fake client has no response")
	}
	response := f.responses[0]
	f.responses = f.responses[1:]
	return response, nil
}

func testService(t *testing.T, options Options) *Service {
	t.Helper()
	dataDir := t.TempDir()
	t.Setenv("SORTA_DIR", dataDir)
	t.Setenv("XDG_CONFIG_HOME", dataDir)
	t.Setenv("HOME", dataDir)
	if options.DataDir == "" {
		options.DataDir = dataDir
	}
	if options.GlobalConfigPath == "" {
		options.GlobalConfigPath = filepath.Join(dataDir, "config")
	}
	return New(options)
}

func makeRoot(t *testing.T) string {
	t.Helper()
	return t.TempDir()
}

func writeFile(t *testing.T, root, rel, contents string) string {
	t.Helper()
	path := filepath.Join(root, filepath.FromSlash(rel))
	if err := os.MkdirAll(filepath.Dir(path), 0755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(contents), 0644); err != nil {
		t.Fatal(err)
	}
	return path
}

func allIDs(plan plans.Plan) []string {
	ids := make([]string, 0, len(plan.Operations))
	for _, op := range plan.Operations {
		ids = append(ids, op.ID)
	}
	return ids
}

func hasOperation(plan plans.Plan, kind, source, destination string) bool {
	for _, op := range plan.Operations {
		if op.Kind == kind && op.Source == source && op.Destination == destination {
			return true
		}
	}
	return false
}

func errorCode(err error) string {
	var planErr *plans.Error
	if errors.As(err, &planErr) {
		return planErr.Code
	}
	return ""
}

func TestPlanRulesIsReadOnlyAndUsesSafeTraversal(t *testing.T) {
	root := makeRoot(t)
	writeFile(t, root, "one.txt", "one")
	writeFile(t, root, "nested/two.txt", "two")
	writeFile(t, root, "ignored.tmp", "tmp")
	writeFile(t, root, ".hidden.txt", "hidden")
	writeFile(t, root, "Package.app/Contents/inside.txt", "package")
	if err := os.Symlink(filepath.Join(root, "one.txt"), filepath.Join(root, "link.txt")); err != nil {
		t.Fatal(err)
	}
	s := testService(t, Options{})
	var events []plans.Progress
	plan, err := s.Plan(context.Background(), Request{Root: root, Mode: "rules", ConfigText: catchAllConfig, Ignore: []string{"*.tmp"}}, func(progress plans.Progress) {
		events = append(events, progress)
	})
	if err != nil {
		t.Fatalf("Plan() error = %v", err)
	}
	canonical, err := filepath.EvalSymlinks(root)
	if err != nil {
		t.Fatal(err)
	}
	if plan.Root != canonical {
		t.Fatalf("Root = %q, want canonical %q", plan.Root, canonical)
	}
	if !hasOperation(plan, plans.KindMove, "one.txt", "Sorted/one.txt") || !hasOperation(plan, plans.KindMove, "nested/two.txt", "Sorted/two.txt") {
		t.Fatalf("expected eligible files in plan: %+v", plan.Operations)
	}
	for _, op := range plan.Operations {
		if op.Source == "ignored.tmp" || strings.Contains(op.Source, "hidden") || strings.Contains(op.Source, "Package.app") || op.Source == "link.txt" {
			t.Errorf("unsafe or ignored path appeared in plan: %+v", op)
		}
	}
	if _, err := os.Stat(filepath.Join(root, "Sorted")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("planning created destination: err=%v", err)
	}
	if _, err := os.Stat(filepath.Join(root, ".sorta")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("planning created app data in selected tree: err=%v", err)
	}
	for _, rel := range []string{"one.txt", "nested/two.txt", "ignored.tmp", "Package.app/Contents/inside.txt"} {
		if _, err := os.Stat(filepath.Join(root, filepath.FromSlash(rel))); err != nil {
			t.Errorf("planning changed source %q: %v", rel, err)
		}
	}
	joinedWarnings := strings.Join(plan.Warnings, "\n")
	if !strings.Contains(joinedWarnings, "symbolic link") || !strings.Contains(joinedWarnings, "Package.app") {
		t.Errorf("expected skip reasons in warnings, got %v", plan.Warnings)
	}
	if len(events) == 0 || events[len(events)-1].Stage != "discovery" {
		t.Errorf("expected a terminal discovery progress event, got %v", events)
	}
}

func TestRecurseLevelZeroIsRootOnlyOnlyWhenExplicit(t *testing.T) {
	root := makeRoot(t)
	writeFile(t, root, "top.txt", "top")
	writeFile(t, root, "nested/one.txt", "one")
	writeFile(t, root, "nested/deeper/two.txt", "two")
	s := testService(t, Options{})
	base := Request{Root: root, Mode: "rules", ConfigText: catchAllConfig}

	rootOnly, err := s.Plan(context.Background(), Request{Root: root, Mode: "rules", ConfigText: catchAllConfig, RecurseLevelSet: true}, nil)
	if err != nil {
		t.Fatalf("root-only Plan() error = %v", err)
	}
	if !hasOperation(rootOnly, plans.KindMove, "top.txt", "Sorted/top.txt") || countFileOperations(rootOnly) != 1 {
		t.Fatalf("explicit recurse level 0 operations = %+v, want only top.txt", rootOnly.Operations)
	}

	depthOne := base
	depthOne.RecurseLevel, depthOne.RecurseLevelSet = 1, true
	plan, err := s.Plan(context.Background(), depthOne, nil)
	if err != nil {
		t.Fatalf("depth-one Plan() error = %v", err)
	}
	if countFileOperations(plan) != 2 || !hasOperation(plan, plans.KindMove, "nested/one.txt", "Sorted/one.txt") {
		t.Fatalf("depth-one operations = %+v, want top and first nested level", plan.Operations)
	}

	defaultDepth, err := s.Plan(context.Background(), base, nil)
	if err != nil {
		t.Fatalf("default-depth Plan() error = %v", err)
	}
	if countFileOperations(defaultDepth) != 3 {
		t.Fatalf("implicit recurse level 0 yielded %d file operations, want all three", countFileOperations(defaultDepth))
	}
}

func countFileOperations(plan plans.Plan) int {
	count := 0
	for _, op := range plan.Operations {
		if op.Kind != plans.KindMkdir {
			count++
		}
	}
	return count
}

func TestPlanRejectsReservedSortaDestinationBeforePreview(t *testing.T) {
	root := makeRoot(t)
	writeFile(t, root, "user.txt", "user data")
	s := testService(t, Options{})
	for _, destination := range []string{".sorta/transactions/bad", ".SORTA/transactions/bad"} {
		configText := "rules:\n  - folder: " + destination + "\n    catch_all: true\n"
		if _, err := s.Plan(context.Background(), Request{Root: root, Mode: "rules", ConfigText: configText}, nil); errorCode(err) != "reserved_path" {
			t.Errorf("reserved target %q plan error = %v", destination, err)
		}
	}
	if _, err := os.Stat(filepath.Join(root, ".sorta")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("reserved path planning created .sorta: err=%v", err)
	}
}

func TestOperationsPageClonesOnlyReturnedOperationData(t *testing.T) {
	s := testService(t, Options{})
	plan := plans.Plan{
		ID: "page-isolation",
		Operations: []plans.Operation{
			{ID: "first", DependsOn: []string{"dependency"}},
			{ID: "second", DependsOn: []string{"first"}},
			{ID: "third", DependsOn: []string{"second"}},
		},
	}
	s.putPlan(plan)

	page, err := s.Operations(plan.ID, 1, 1)
	if err != nil {
		t.Fatalf("Operations() error = %v", err)
	}
	if page.Total != len(plan.Operations) || page.NextCursor != 2 || len(page.Operations) != 1 {
		t.Fatalf("unexpected page metadata: %+v", page)
	}
	page.Operations[0].ID = "mutated"
	page.Operations[0].DependsOn[0] = "mutated dependency"

	stored, err := s.GetPlan(plan.ID)
	if err != nil {
		t.Fatalf("GetPlan() error = %v", err)
	}
	if stored.Operations[1].ID != "second" || stored.Operations[1].DependsOn[0] != "first" {
		t.Fatalf("page mutations changed stored plan: %+v", stored.Operations[1])
	}
}

func TestOperationsPaginationAndSelectionDependencies(t *testing.T) {
	root := makeRoot(t)
	for i := 0; i < 525; i++ {
		writeFile(t, root, "item_"+strconv.Itoa(i)+".txt", "content")
	}
	s := testService(t, Options{})
	plan, err := s.Plan(context.Background(), Request{Root: root, Mode: "rules", ConfigText: catchAllConfig}, nil)
	if err != nil {
		t.Fatalf("Plan() error = %v", err)
	}
	first, err := s.Operations(plan.ID, 0, 1000)
	if err != nil {
		t.Fatal(err)
	}
	if len(first.Operations) != 500 || first.NextCursor != 500 || first.Total != 526 {
		t.Fatalf("first page = count %d, next %d, total %d", len(first.Operations), first.NextCursor, first.Total)
	}
	second, err := s.Operations(plan.ID, first.NextCursor, 500)
	if err != nil {
		t.Fatal(err)
	}
	if len(second.Operations) != 26 || second.NextCursor != second.Total || second.Total != first.Total {
		t.Fatalf("second page = count %d, next %d, total %d", len(second.Operations), second.NextCursor, second.Total)
	}
	if _, err := s.Operations(plan.ID, -1, 10); errorCode(err) != "invalid_cursor" {
		t.Fatalf("negative cursor error = %v", err)
	}
	var move plans.Operation
	var mkdir plans.Operation
	for _, op := range plan.Operations {
		if op.Kind == plans.KindMkdir {
			mkdir = op
		}
		if op.Kind == plans.KindMove {
			move = op
		}
	}
	if _, err := s.Validate(context.Background(), plan.ID, []string{move.ID}); errorCode(err) != "dependency_required" {
		t.Fatalf("move without required mkdir error = %v", err)
	}
	if _, err := s.Validate(context.Background(), plan.ID, []string{mkdir.ID, move.ID}); err != nil {
		t.Fatalf("complete dependency selection failed validation: %v", err)
	}
}

func TestDuplicateGroupsKeeperAndFullFingerprint(t *testing.T) {
	root := makeRoot(t)
	writeFile(t, root, "a.txt", "same bytes")
	writeFile(t, root, "b.txt", "same bytes")
	writeFile(t, root, "c.txt", "same bytes")
	s := testService(t, Options{})
	first, err := s.Plan(context.Background(), Request{Root: root, Mode: "duplicates"}, nil)
	if err != nil {
		t.Fatalf("Plan() error = %v", err)
	}
	if len(first.DuplicateGroups) != 1 {
		t.Fatalf("duplicate groups = %v, want one", first.DuplicateGroups)
	}
	group := first.DuplicateGroups[0]
	if group.Keeper != "a.txt" || strings.Join(group.Members, ",") != "a.txt,b.txt,c.txt" {
		t.Fatalf("unexpected default duplicate group: %+v", group)
	}
	if group.Fingerprints["a.txt"].SHA256 == "" || group.Fingerprints["b.txt"].SHA256 == "" || group.Fingerprints["c.txt"].SHA256 == "" {
		t.Fatalf("duplicate group does not carry a full fingerprint for every member: %+v", group.Fingerprints)
	}
	if len(first.Operations) != 5 {
		t.Fatalf("operations = %d, want 3 holding dirs + 2 moves", len(first.Operations))
	}
	for _, op := range first.Operations {
		if op.Kind == "dedupe" && (op.Fingerprint.SHA256 == "" || op.GroupID != group.ID) {
			t.Errorf("dedupe operation lacks full grouped identity: %+v", op)
		}
	}
	changed, err := s.Plan(context.Background(), Request{Root: root, Mode: "duplicates", Keepers: map[string]string{group.ID: "c.txt"}}, nil)
	if err != nil {
		t.Fatalf("Plan() with selected keeper error = %v", err)
	}
	if changed.DuplicateGroups[0].Keeper != "c.txt" {
		t.Fatalf("selected keeper = %q, want c.txt", changed.DuplicateGroups[0].Keeper)
	}
	for _, op := range changed.Operations {
		if op.Kind == "dedupe" && op.Source == "c.txt" {
			t.Fatalf("selected keeper was scheduled to move: %+v", op)
		}
	}
	var dedupe plans.Operation
	for _, op := range changed.Operations {
		if op.Kind == "dedupe" {
			dedupe = op
			break
		}
	}
	if _, err := s.Validate(context.Background(), changed.ID, []string{dedupe.ID}); errorCode(err) != "dependency_required" {
		t.Fatalf("dedupe without holding directory dependencies error = %v", err)
	}
	if _, err := s.Validate(context.Background(), changed.ID, allIDs(changed)); err != nil {
		t.Fatalf("complete dedupe selection failed validation: %v", err)
	}
}

func TestChangedDuplicateKeeperInvalidatesPlan(t *testing.T) {
	root := makeRoot(t)
	keeper := writeFile(t, root, "a.txt", "same")
	writeFile(t, root, "b.txt", "same")
	s := testService(t, Options{})
	plan, err := s.Plan(context.Background(), Request{Root: root, Mode: "duplicates"}, nil)
	if err != nil {
		t.Fatalf("Plan() error = %v", err)
	}
	before, err := os.Stat(keeper)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(keeper, []byte("evil"), 0644); err != nil {
		t.Fatal(err)
	}
	if err := os.Chtimes(keeper, before.ModTime(), before.ModTime()); err != nil {
		t.Fatal(err)
	}
	if _, err := s.Validate(context.Background(), plan.ID, allIDs(plan)); errorCode(err) != "stale_plan" {
		t.Fatalf("validation after keeper content change error = %v", err)
	}
}

func TestStalePlanAndCancellation(t *testing.T) {
	root := makeRoot(t)
	writeFile(t, root, "a.txt", "old")
	s := testService(t, Options{})
	plan, err := s.Plan(context.Background(), Request{Root: root, Mode: "rules", ConfigText: catchAllConfig}, nil)
	if err != nil {
		t.Fatal(err)
	}
	writeFile(t, root, "a.txt", "changed size")
	if _, err := s.Validate(context.Background(), plan.ID, allIDs(plan)); errorCode(err) != "stale_plan" {
		t.Fatalf("validation of modified source error = %v", err)
	}
	canceled, cancel := context.WithCancel(context.Background())
	cancel()
	if _, err := s.Plan(canceled, Request{Root: root, Mode: "rules", ConfigText: catchAllConfig}, nil); !errors.Is(err, context.Canceled) {
		t.Fatalf("canceled planning error = %v", err)
	}
	if _, err := snapshotContent(canceled, filepath.Join(root, "a.txt")); !errors.Is(err, context.Canceled) {
		t.Fatalf("canceled content hash error = %v", err)
	}
}

func TestApplyIdempotencyAndUndo(t *testing.T) {
	root := makeRoot(t)
	writeFile(t, root, "a.txt", "content")
	s := testService(t, Options{})
	plan, err := s.Plan(context.Background(), Request{Root: root, Mode: "rules", ConfigText: catchAllConfig}, nil)
	if err != nil {
		t.Fatal(err)
	}
	first, err := s.Apply(context.Background(), plan.ID, allIDs(plan), "request-1", nil)
	if err != nil {
		t.Fatalf("Apply() error = %v", err)
	}
	if first.Status != transactions.StatusCommitted {
		t.Fatalf("apply status = %q", first.Status)
	}
	second, err := s.Apply(context.Background(), plan.ID, allIDs(plan), "request-1", nil)
	if err != nil {
		t.Fatalf("idempotent retry error = %v", err)
	}
	if second.ID != first.ID {
		t.Fatalf("retry id = %q, want existing %q", second.ID, first.ID)
	}
	if _, err := os.Stat(filepath.Join(root, "Sorted", "a.txt")); err != nil {
		t.Fatalf("planned destination missing: %v", err)
	}
	history, err := s.History(context.Background(), root)
	if err != nil || len(history) != 1 {
		t.Fatalf("history count=%d err=%v", len(history), err)
	}
	undo, err := s.PlanUndo(context.Background(), root, first.ID)
	if err != nil {
		t.Fatalf("PlanUndo() error = %v", err)
	}
	undoResult, err := s.Apply(context.Background(), undo.ID, allIDs(undo), "undo-request-1", nil)
	if err != nil {
		t.Fatalf("Apply undo error = %v", err)
	}
	if undoResult.Status != transactions.StatusCommitted || undoResult.UndoOf != first.ID {
		t.Fatalf("unexpected undo result: %+v", undoResult)
	}
	if _, err := os.Stat(filepath.Join(root, "a.txt")); err != nil {
		t.Fatalf("undo did not restore source: %v", err)
	}
}

func TestConfigSavePreservesTextAndRejectsLostUpdateAndTraversal(t *testing.T) {
	root := makeRoot(t)
	s := testService(t, Options{})
	doc, err := s.Config(context.Background(), root, "")
	if err != nil {
		t.Fatalf("Config() error = %v", err)
	}
	if _, err := os.Stat(filepath.Join(root, ".sorta")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("config read created project config directory: err=%v", err)
	}
	text := "# Keep this comment\nrules:\n  - folder: Sorted\n    catch_all: true\n"
	saved, err := s.SaveConfig(context.Background(), root, "", text, doc.Revision)
	if err != nil {
		t.Fatalf("SaveConfig() error = %v", err)
	}
	if saved.Text != text || saved.Revision == doc.Revision {
		t.Fatalf("saved document did not preserve text or revision: %+v", saved)
	}
	loaded, err := s.Config(context.Background(), root, "")
	if err != nil || loaded.Text != text || !strings.Contains(loaded.Text, "# Keep this comment") {
		t.Fatalf("loaded config = %q err=%v", loaded.Text, err)
	}
	otherService := New(Options{DataDir: s.options.DataDir, GlobalConfigPath: s.options.GlobalConfigPath})
	if _, err := otherService.SaveConfig(context.Background(), root, "", "rules:\n  - folder: New\n    catch_all: true\n", doc.Revision); errorCode(err) != "config_revision_conflict" {
		t.Fatalf("stale revision error = %v", err)
	}
	if _, err := s.SaveConfig(context.Background(), root, "../outside/config", text, ""); errorCode(err) != "config_path_escape" {
		t.Fatalf("relative path traversal error = %v", err)
	}
	if _, err := os.Stat(filepath.Join(filepath.Dir(root), "outside", "config")); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("traversal path created data: err=%v", err)
	}
}

func TestProjectConfigSymlinkCannotEscapeRoot(t *testing.T) {
	root := makeRoot(t)
	external := makeRoot(t)
	writeFile(t, external, "config", "rules:\n  - folder: External\n    catch_all: true\n")
	if err := os.Symlink(external, filepath.Join(root, ".sorta")); err != nil {
		t.Fatal(err)
	}
	s := testService(t, Options{})
	if _, err := s.Config(context.Background(), root, ""); errorCode(err) != "config_path_escape" {
		t.Fatalf("Config() through project symlink error = %v", err)
	}
	if _, err := s.SaveConfig(context.Background(), root, "", catchAllConfig, ""); errorCode(err) != "config_path_escape" {
		t.Fatalf("SaveConfig() through project symlink error = %v", err)
	}
	if got, err := os.ReadFile(filepath.Join(external, "config")); err != nil || !strings.Contains(string(got), "External") {
		t.Fatalf("external config was changed: %q err=%v", got, err)
	}
}

func TestExplicitExternalConfigUsesCanonicalParentAndRevisionChecks(t *testing.T) {
	root := makeRoot(t)
	external := makeRoot(t)
	alias := filepath.Join(t.TempDir(), "external-link")
	if err := os.Symlink(external, alias); err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(alias, "config")
	text := "rules:\n  - folder: External\n    catch_all: true\n"
	if err := os.WriteFile(filepath.Join(external, "config"), []byte(text), 0644); err != nil {
		t.Fatal(err)
	}
	s := testService(t, Options{})
	doc, err := s.Config(context.Background(), root, path)
	if err != nil || doc.Text != text {
		t.Fatalf("Config() explicit external path = %+v err=%v", doc, err)
	}
	updated := "rules:\n  - folder: Updated\n    catch_all: true\n"
	if _, err := s.SaveConfig(context.Background(), root, path, updated, doc.Revision); err != nil {
		t.Fatalf("SaveConfig() explicit external path error = %v", err)
	}
	data, err := os.ReadFile(filepath.Join(external, "config"))
	if err != nil || string(data) != updated {
		t.Fatalf("canonical external config = %q err=%v", data, err)
	}
}

func TestAIPlanRejectsMalformedResponsesAndKeepsContinuationBound(t *testing.T) {
	root := makeRoot(t)
	writeFile(t, root, "a.txt", "content")
	client := &fakeClient{responses: []string{`{"summary":"Need details","request_filenames":["Which folder?"],"actions":[]}`, `{"summary":"sort text","actions":[{"kind":"sort_rule","sort_rule":{"folder":"Docs","keywords":[".txt"]}}]}`}}
	s := testService(t, Options{Client: client})
	first, err := s.Plan(context.Background(), Request{Root: root, Mode: "goal", Instruction: "organize files", APIKey: "temporary-key", BaseURL: "https://provider.example"}, nil)
	if err != nil {
		t.Fatalf("initial goal plan error = %v", err)
	}
	if first.ContinuationID == "" || len(first.Questions) != 1 || len(first.Operations) != 0 {
		t.Fatalf("unexpected clarification plan: %+v", first)
	}
	state := s.pending[first.ContinuationID]
	if state.request.APIKey != "" || state.request.BaseURL != "" {
		t.Fatal("continuation retained transient credentials")
	}
	if _, err := s.Plan(context.Background(), Request{Root: t.TempDir(), ContinuationID: first.ContinuationID, Answers: []string{"Documents"}}, nil); errorCode(err) != "continuation_root_mismatch" {
		t.Fatalf("wrong root continuation error = %v", err)
	}
	second, err := s.Plan(context.Background(), Request{Root: root, ContinuationID: first.ContinuationID, Answers: []string{"Documents"}}, nil)
	if err != nil {
		t.Fatalf("continuation plan error = %v", err)
	}
	if second.ContinuationID != "" || !hasOperation(second, plans.KindMove, "a.txt", "Docs/a.txt") {
		t.Fatalf("unexpected continued plan: %+v", second)
	}
	if !strings.Contains(client.requests[1], "Documents") {
		t.Errorf("clarification answer was not sent to model: %q", client.requests[1])
	}
	for _, response := range []string{
		`{"summary":"x","actions":[],"unknown":true}`,
		`{"summary":"x","summary":"y","actions":[]}`,
		`{"summary":"x","actions":[]} trailing`,
	} {
		if _, err := parseGoalPlan(response); errorCode(err) != "invalid_model_output" {
			t.Errorf("parseGoalPlan(%q) error = %v", response, err)
		}
	}
}

func TestAIContinuationRejectsReplacementAtSamePath(t *testing.T) {
	parent := t.TempDir()
	root := filepath.Join(parent, "selected")
	if err := os.Mkdir(root, 0755); err != nil {
		t.Fatal(err)
	}
	writeFile(t, root, "a.txt", "content")
	client := &fakeClient{responses: []string{`{"summary":"Need details","request_filenames":["Which folder?"],"actions":[]}`}}
	s := testService(t, Options{Client: client})
	first, err := s.Plan(context.Background(), Request{Root: root, Mode: "goal", Instruction: "organize files"}, nil)
	if err != nil {
		t.Fatalf("initial goal plan error = %v", err)
	}
	oldRoot := root + ".old"
	if err := os.Rename(root, oldRoot); err != nil {
		t.Fatal(err)
	}
	if err := os.Mkdir(root, 0755); err != nil {
		t.Fatal(err)
	}
	writeFile(t, root, "a.txt", "content")
	if _, err := s.Plan(context.Background(), Request{Root: root, ContinuationID: first.ContinuationID, Answers: []string{"Documents"}}, nil); errorCode(err) != "continuation_root_changed" {
		t.Fatalf("continuation against replacement folder error = %v", err)
	}
	if len(client.requests) != 1 {
		t.Fatalf("continuation invoked model for replacement folder: calls=%d", len(client.requests))
	}
}

func TestGoalSnapshotHonorsIgnoreRulesAndSendsNamesOnly(t *testing.T) {
	root := makeRoot(t)
	writeFile(t, root, "visible.txt", "private-content-marker")
	writeFile(t, root, "ignored.tmp", "ignored-content-marker")
	client := &fakeClient{responses: []string{`{"summary":"No changes needed","actions":[]}`}}
	s := testService(t, Options{Client: client})
	if _, err := s.Plan(context.Background(), Request{Root: root, Mode: "goal", Instruction: "organize", Ignore: []string{"*.tmp"}}, nil); err != nil {
		t.Fatalf("Plan() error = %v", err)
	}
	if len(client.requests) != 1 {
		t.Fatalf("model request count = %d, want 1", len(client.requests))
	}
	if !strings.Contains(client.requests[0], "visible.txt") || strings.Contains(client.requests[0], "ignored.tmp") {
		t.Fatalf("goal snapshot did not honor ignore rules: %q", client.requests[0])
	}
	if strings.Contains(client.requests[0], "private-content-marker") || strings.Contains(client.requests[0], "ignored-content-marker") {
		t.Fatalf("goal prompt included file contents: %q", client.requests[0])
	}
}

func TestGoalCompilesProjectedSortThenRenameBeforeApply(t *testing.T) {
	root := makeRoot(t)
	writeFile(t, root, "My File.txt", "content")
	client := &fakeClient{responses: []string{`{"summary":"Put text in Docs and use kebab case","actions":[{"kind":"sort_rule","sort_rule":{"folder":"Docs","keywords":[".txt"]}},{"kind":"rename","rename":{"files":["My File.txt"],"hints":[]}}]}`}}
	s := testService(t, Options{Client: client})
	plan, err := s.Plan(context.Background(), Request{Root: root, Mode: "goal", Instruction: "sort and rename", Case: "kebab"}, nil)
	if err != nil {
		t.Fatalf("Plan() error = %v", err)
	}
	if len(plan.Operations) != 2 || !hasOperation(plan, plans.KindMkdir, "", "Docs") || !hasOperation(plan, plans.KindMove, "My File.txt", "Docs/my-file.txt") {
		t.Fatalf("projected actions were not compiled into a concrete graph: %+v", plan.Operations)
	}
	requestCount := len(client.requests)
	if _, err := s.Apply(context.Background(), plan.ID, allIDs(plan), "goal-apply", nil); err != nil {
		t.Fatalf("Apply() error = %v", err)
	}
	if len(client.requests) != requestCount {
		t.Fatalf("apply called model provider: calls before=%d after=%d", requestCount, len(client.requests))
	}
	if _, err := os.Stat(filepath.Join(root, "Docs", "my-file.txt")); err != nil {
		t.Fatalf("compiled destination missing: %v", err)
	}
}

func TestGoalRejectsMovingDuplicateKeeperBeforePreview(t *testing.T) {
	root := makeRoot(t)
	writeFile(t, root, "a.txt", "same contents")
	writeFile(t, root, "b.txt", "same contents")
	client := &fakeClient{responses: []string{`{"summary":"Sort text files then deduplicate","actions":[{"kind":"sort_rule","sort_rule":{"folder":"Sorted","keywords":[".txt"]}},{"kind":"dedupe"}]}`}}
	s := testService(t, Options{Client: client})
	_, err := s.Plan(context.Background(), Request{Root: root, Mode: "goal", Instruction: "sort and deduplicate"}, nil)
	if errorCode(err) != "unsupported_action_composition" {
		t.Fatalf("goal plan that moves its duplicate keeper returned err=%v", err)
	}
	for _, rel := range []string{"a.txt", "b.txt"} {
		if _, err := os.Stat(filepath.Join(root, rel)); err != nil {
			t.Errorf("planning changed %q: %v", rel, err)
		}
	}
}

func TestAIRenameUsesInjectedProviderAndRejectsUnsafeName(t *testing.T) {
	root := makeRoot(t)
	writeFile(t, root, "a.txt", "content")
	client := &fakeClient{responses: []string{`{"filenames":["../escape.txt"]}`}}
	s := testService(t, Options{Client: client})
	_, err := s.Plan(context.Background(), Request{Root: root, Mode: "ai_rename"}, nil)
	if errorCode(err) != "invalid_model_output" {
		t.Fatalf("unsafe model name error = %v", err)
	}
	if _, err := os.Stat(filepath.Join(root, "a.txt")); err != nil {
		t.Fatalf("planning changed source: %v", err)
	}
	for _, response := range []string{
		`{"filenames":["safe.txt"]} trailing`,
		`{"filenames":["safe.txt"],"filenames":["again.txt"]}`,
	} {
		client := &fakeClient{responses: []string{response}}
		service := testService(t, Options{Client: client})
		if _, err := service.Plan(context.Background(), Request{Root: root, Mode: "ai_rename"}, nil); errorCode(err) != "invalid_model_output" {
			t.Errorf("AI rename response %q error = %v", response, err)
		}
	}
}

func TestRenameCycleIsARequiredSelectionGroup(t *testing.T) {
	root := makeRoot(t)
	writeFile(t, root, "a.txt", "from-a")
	writeFile(t, root, "b.txt", "from-b")
	client := &fakeClient{responses: []string{`{"filenames":["b.txt","a.txt"]}`}}
	s := testService(t, Options{Client: client})
	plan, err := s.Plan(context.Background(), Request{Root: root, Mode: "ai_rename"}, nil)
	if err != nil {
		t.Fatalf("Plan() error = %v", err)
	}
	if len(plan.Operations) != 2 || plan.Operations[0].GroupID == "" || plan.Operations[0].GroupID != plan.Operations[1].GroupID {
		t.Fatalf("rename cycle is not grouped: %+v", plan.Operations)
	}
	if _, err := s.Validate(context.Background(), plan.ID, []string{plan.Operations[0].ID}); errorCode(err) != "dependency_required" {
		t.Fatalf("partial cycle selection error = %v", err)
	}
	if _, err := s.Validate(context.Background(), plan.ID, allIDs(plan)); err != nil {
		t.Fatalf("complete cycle selection failed validation: %v", err)
	}
	if _, err := s.Apply(context.Background(), plan.ID, allIDs(plan), "swap-request", nil); err != nil {
		t.Fatalf("apply rename cycle error = %v", err)
	}
	contentsA, err := os.ReadFile(filepath.Join(root, "a.txt"))
	if err != nil || string(contentsA) != "from-b" {
		t.Fatalf("a.txt contents = %q err=%v", contentsA, err)
	}
	contentsB, err := os.ReadFile(filepath.Join(root, "b.txt"))
	if err != nil || string(contentsB) != "from-a" {
		t.Fatalf("b.txt contents = %q err=%v", contentsB, err)
	}
}
