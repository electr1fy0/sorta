package rename

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/electr1fy0/sorta/internal/core"
	"github.com/electr1fy0/sorta/internal/llm"
)

type mockLLMClient struct {
	responses []string
	errors    []error
	callCount int
}

func (m *mockLLMClient) Run(ctx context.Context, req llm.Request) (string, error) {
	idx := m.callCount
	m.callCount++
	if idx < len(m.errors) && m.errors[idx] != nil {
		return "", m.errors[idx]
	}
	if idx < len(m.responses) {
		return m.responses[idx], nil
	}
	return `{"filenames": []}`, nil
}

func TestParseCaseType(t *testing.T) {
	tests := []struct {
		input string
		want  CaseType
		err   bool
	}{
		{"snake", CaseSnake, false},
		{"kebab", CaseKebab, false},
		{"camel", CaseCamel, false},
		{"pascal", CasePascal, false},
		{"upper", CaseUpper, false},
		{"lower", CaseLower, false},
		{"title", CaseTitle, false},
		{"none", CaseNone, false},
		{"", CaseNone, false},
		{"invalid", CaseNone, true},
	}

	for _, tc := range tests {
		got, err := ParseCaseType(tc.input)
		if (err != nil) != tc.err {
			t.Errorf("ParseCaseType(%q) err = %v, wantErr %v", tc.input, err, tc.err)
		}
		if got != tc.want {
			t.Errorf("ParseCaseType(%q) = %v, want %v", tc.input, got, tc.want)
		}
	}
}

func TestCaseTypeString(t *testing.T) {
	cases := []struct {
		c    CaseType
		want string
	}{
		{CaseSnake, "snake"},
		{CaseKebab, "kebab"},
		{CaseCamel, "camel"},
		{CasePascal, "pascal"},
		{CaseUpper, "upper"},
		{CaseLower, "lower"},
		{CaseTitle, "title"},
		{CaseNone, "none"},
		{CaseType(99), "none"},
	}

	for _, tc := range cases {
		if got := tc.c.String(); got != tc.want {
			t.Errorf("CaseType(%d).String() = %q, want %q", tc.c, got, tc.want)
		}
	}
}

func TestCaseTypeApply(t *testing.T) {
	tests := []struct {
		c        CaseType
		filename string
		want     string
	}{
		{CaseNone, "my_file.txt", "my_file.txt"},
		{CaseSnake, "MyFile_name.txt", "my_file_name.txt"},
		{CaseKebab, "MyFile_name.txt", "my-file-name.txt"},
		{CaseCamel, "my_file_name.txt", "myFileName.txt"},
		{CasePascal, "my_file_name.txt", "MyFileName.txt"},
		{CaseUpper, "my_file_name.txt", "MY_FILE_NAME.txt"},
		{CaseLower, "my_file_name.txt", "my file name.txt"},
		{CaseTitle, "my_file_name.txt", "My File Name.txt"},
		{CaseType(99), "my_file.txt", "my_file.txt"},
		{CaseSnake, "", ""},
		{CaseSnake, "already_snake.txt", "already_snake.txt"},
		{CaseSnake, "simple", "simple"},
		{CaseCamel, "HTMLParserTest.go", "htmlParserTest.go"},
	}

	for _, tc := range tests {
		got := tc.c.Apply(tc.filename)
		if got != tc.want {
			t.Errorf("Apply(%v, %q) = %q, want %q", tc.c, tc.filename, got, tc.want)
		}
	}
}

func TestBinaryExtAndPathTraversal(t *testing.T) {
	if !isBinaryExt("photo.jpg") {
		t.Error("expected photo.jpg to be binary")
	}
	if isBinaryExt("notes.txt") {
		t.Error("expected notes.txt to not be binary")
	}

	if !hasPathTraversal("../secret.txt") {
		t.Error("expected ../secret.txt to have path traversal")
	}
	if !hasPathTraversal("sub/file.txt") {
		t.Error("expected sub/file.txt to have path traversal")
	}
	if !hasPathTraversal(`sub\file.txt`) {
		t.Error("expected sub\\file.txt to have path traversal")
	}
	if hasPathTraversal("normal_file.txt") {
		t.Error("expected normal_file.txt to not have path traversal")
	}
}

func TestRenamer_Decide_EmptyFiles(t *testing.T) {
	r := NewCaseRenamer(CaseSnake)
	ops, err := r.Decide(context.Background(), nil)
	if err != nil || ops != nil {
		t.Errorf("expected (nil, nil), got (%v, %v)", ops, err)
	}
}

func TestRenamer_Decide_CaseOnly(t *testing.T) {
	dir := t.TempDir()

	f1 := filepath.Join(dir, "MyFile.txt")
	f2 := filepath.Join(dir, "unchanged.txt")
	f3 := filepath.Join(dir, "exists.txt")
	_ = os.WriteFile(f1, []byte("1"), 0644)
	_ = os.WriteFile(f2, []byte("2"), 0644)
	_ = os.WriteFile(f3, []byte("3"), 0644)
	// Target collision on disk
	_ = os.WriteFile(filepath.Join(dir, "exists_renamed.txt"), []byte("exists"), 0644)

	r := NewCaseRenamer(CaseSnake)
	files := []core.FileEntry{
		{RootDir: dir, SourcePath: f1, Size: 1},
		{RootDir: dir, SourcePath: f2, Size: 2}, // unchanged in snake case -> skip
		{RootDir: dir, SourcePath: f1, Size: 1}, // duplicate entry in batch -> resolves collision _v1
	}

	ops, err := r.Decide(context.Background(), files)
	if err != nil {
		t.Fatalf("Decide failed: %v", err)
	}

	if len(ops) != 3 {
		t.Fatalf("expected 3 operations, got %d", len(ops))
	}
	if ops[0].OpType != core.OpRename || filepath.Base(ops[0].DestPath) != "my_file.txt" {
		t.Errorf("op[0] = %v, want rename to my_file.txt", ops[0])
	}
	if ops[1].OpType != core.OpSkip {
		t.Errorf("op[1] = %v, want OpSkip", ops[1])
	}
	if ops[2].OpType != core.OpRename || filepath.Base(ops[2].DestPath) != "my_file_v1.txt" {
		t.Errorf("op[2] = %v, want rename to my_file_v1.txt", ops[2])
	}

	// Test existing destination on disk triggers OpSkip
	r2 := NewCaseRenamer(CaseNone)
	r2.SetCaseType(CaseNone)
	ops2, err := r2.Decide(context.Background(), []core.FileEntry{
		{RootDir: dir, SourcePath: filepath.Join(dir, "exists_renamed.txt")},
	})
	if err != nil {
		t.Fatalf("Decide failed: %v", err)
	}
	if len(ops2) != 1 || ops2[0].OpType != core.OpSkip {
		t.Errorf("expected skip for existing dest file, got %v", ops2)
	}
}

func TestRenamer_Decide_LLM(t *testing.T) {
	dir := t.TempDir()
	f1 := filepath.Join(dir, "doc1.txt")
	f2 := filepath.Join(dir, "pic.jpg") // binary extension -> should be skipped
	_ = os.WriteFile(f1, []byte("hello"), 0644)
	_ = os.WriteFile(f2, []byte("binary"), 0644)

	mockClient := &mockLLMClient{
		responses: []string{
			`{"filenames": ["renamed_doc.txt"]}`,
		},
	}

	r := NewRenamer(mockClient, "test-model", []string{"hint1"})
	r.SetCaseType(CaseSnake)

	// All binary files case
	binaryOps, err := r.Decide(context.Background(), []core.FileEntry{
		{RootDir: dir, SourcePath: f2},
	})
	if err != nil {
		t.Fatalf("Decide binary only: %v", err)
	}
	if len(binaryOps) != 1 || binaryOps[0].OpType != core.OpSkip {
		t.Errorf("expected binary skip, got %v", binaryOps)
	}

	// Mixed binary and text files
	files := []core.FileEntry{
		{RootDir: dir, SourcePath: f1, Size: 5},
		{RootDir: dir, SourcePath: f2, Size: 6},
	}
	ops, err := r.Decide(context.Background(), files)
	if err != nil {
		t.Fatalf("Decide failed: %v", err)
	}

	foundRename := false
	foundSkip := false
	for _, op := range ops {
		if op.OpType == core.OpRename && filepath.Base(op.DestPath) == "renamed_doc.txt" {
			foundRename = true
		}
		if op.OpType == core.OpSkip && op.File.SourcePath == f2 {
			foundSkip = true
		}
	}
	if !foundRename || !foundSkip {
		t.Errorf("expected rename and skip, got %v", ops)
	}
}

func TestRenamer_Decide_LLM_EdgeCases(t *testing.T) {
	dir := t.TempDir()
	f1 := filepath.Join(dir, "file1.txt")
	f2 := filepath.Join(dir, "file2.txt")
	_ = os.WriteFile(f1, []byte("1"), 0644)
	_ = os.WriteFile(f2, []byte("2"), 0644)

	// Path traversal response and unchanged response
	mockClient := &mockLLMClient{
		responses: []string{
			`{"filenames": ["../escape.txt", "file2.txt"]}`,
		},
	}
	r := NewRenamer(mockClient, "test-model", []string{"some hint"})
	ops, err := r.Decide(context.Background(), []core.FileEntry{
		{RootDir: dir, SourcePath: f1},
		{RootDir: dir, SourcePath: f2},
	})
	if err != nil {
		t.Fatalf("Decide failed: %v", err)
	}
	if len(ops) != 2 || ops[0].OpType != core.OpSkip || ops[1].OpType != core.OpSkip {
		t.Errorf("expected both to be skipped, got %v", ops)
	}

	// Existing file collision on disk
	_ = os.WriteFile(filepath.Join(dir, "existing.txt"), []byte("e"), 0644)
	mockClient2 := &mockLLMClient{
		responses: []string{
			`{"filenames": ["existing.txt"]}`,
		},
	}
	r2 := NewRenamer(mockClient2, "test-model", []string{"hint"})
	ops2, err := r2.Decide(context.Background(), []core.FileEntry{
		{RootDir: dir, SourcePath: f1},
	})
	if err != nil {
		t.Fatalf("Decide failed: %v", err)
	}
	if len(ops2) != 1 || ops2[0].OpType != core.OpSkip {
		t.Errorf("expected skip on existing dest, got %v", ops2)
	}

	// JSON unmarshal error
	mockClientBadJSON := &mockLLMClient{
		responses: []string{`not a json`},
	}
	rBad := NewRenamer(mockClientBadJSON, "test-model", []string{"hint"})
	_, err = rBad.Decide(context.Background(), []core.FileEntry{{RootDir: dir, SourcePath: f1}})
	if err == nil {
		t.Fatal("expected JSON unmarshal error, got nil")
	}

	// Mismatched length error
	mockClientLength := &mockLLMClient{
		responses: []string{`{"filenames": []}`},
	}
	rLen := NewRenamer(mockClientLength, "test-model", []string{"hint"})
	_, err = rLen.Decide(context.Background(), []core.FileEntry{{RootDir: dir, SourcePath: f1}})
	if err == nil {
		t.Fatal("expected mismatched length error, got nil")
	}
}

func TestRetryLLM(t *testing.T) {
	orig := retryBackoff
	retryBackoff = []time.Duration{10 * time.Millisecond, 20 * time.Millisecond}
	defer func() { retryBackoff = orig }()

	// 1. Success on second attempt
	calls := 0
	res, err := retryLLM(context.Background(), func() (string, error) {
		calls++
		if calls == 1 {
			return "", errors.New("temporary error")
		}
		return "success", nil
	})
	if err != nil || res != "success" {
		t.Errorf("retryLLM got (%q, %v), want (success, nil)", res, err)
	}

	// 2. All attempts fail
	_, err = retryLLM(context.Background(), func() (string, error) {
		return "", errors.New("permanent failure")
	})
	if err == nil {
		t.Fatal("expected error, got nil")
	}

	// 3. Context cancelled during retry
	ctx, cancel := context.WithCancel(context.Background())
	calls2 := 0
	_, err = retryLLM(ctx, func() (string, error) {
		calls2++
		cancel()
		return "", errors.New("cancel me")
	})
	if !errors.Is(err, context.Canceled) {
		t.Errorf("expected context.Canceled, got %v", err)
	}
}

func TestSelectionSorter(t *testing.T) {
	dir := t.TempDir()
	f1 := filepath.Join(dir, "f1.txt")
	f2 := filepath.Join(dir, "f2.txt")
	_ = os.WriteFile(f1, []byte("1"), 0644)
	_ = os.WriteFile(f2, []byte("2"), 0644)

	mockClient := &mockLLMClient{
		responses: []string{`{"filenames": ["f1_renamed.txt"]}`},
	}

	// 1. Empty allowed list: passes all files to renamer
	sorterEmpty := NewSelectionSorterWithClient(mockClient, nil, []string{"hint"})
	opsEmpty, err := sorterEmpty.Decide(context.Background(), []core.FileEntry{
		{RootDir: dir, SourcePath: f1},
	})
	if err != nil {
		t.Fatalf("Decide failed: %v", err)
	}
	if len(opsEmpty) != 1 || opsEmpty[0].OpType != core.OpRename {
		t.Errorf("expected rename, got %v", opsEmpty)
	}

	// 2. With allowed list: f1 allowed, f2 filtered (OpSkip)
	mockClient2 := &mockLLMClient{
		responses: []string{`{"filenames": ["f1_renamed.txt"]}`},
	}
	sorter := NewSelectionSorterWithClient(mockClient2, []string{"f1.txt"}, []string{"hint"})
	ops, err := sorter.Decide(context.Background(), []core.FileEntry{
		{RootDir: dir, SourcePath: f1},
		{RootDir: dir, SourcePath: f2},
	})
	if err != nil {
		t.Fatalf("Decide failed: %v", err)
	}
	if len(ops) != 2 {
		t.Fatalf("expected 2 ops, got %d", len(ops))
	}
	if ops[0].OpType != core.OpSkip || ops[0].File.SourcePath != f2 {
		t.Errorf("ops[0] expected skip for f2, got %v", ops[0])
	}
	if ops[1].OpType != core.OpRename || filepath.Base(ops[1].DestPath) != "f1_renamed.txt" {
		t.Errorf("ops[1] expected rename to f1_renamed.txt, got %v", ops[1])
	}

	// 3. NewSelectionSorter constructor without API key
	t.Setenv("GROQ_API_KEY", "")
	_, err = NewSelectionSorter([]string{"a"}, nil)
	if err == nil {
		t.Fatal("expected error without GROQ_API_KEY")
	}

	// 4. NewSelectionSorter with API key
	t.Setenv("GROQ_API_KEY", "test-key")
	sValid, err := NewSelectionSorter([]string{"a"}, nil)
	if err != nil || sValid == nil {
		t.Fatalf("expected NewSelectionSorter success, got %v", err)
	}

	// 5. SelectionSorter Decide with error from underlying renamer
	mockClientErr := &mockLLMClient{
		errors: []error{errors.New("llm failed")},
	}
	sorterErr := NewSelectionSorterWithClient(mockClientErr, []string{"f1.txt"}, []string{"hint"})
	_, err = sorterErr.Decide(context.Background(), []core.FileEntry{{RootDir: dir, SourcePath: f1}})
	if err == nil {
		t.Fatal("expected Decide error, got nil")
	}

	// 6. Renamer with LLM without hints
	rNoHints := NewRenamer(mockClient, "test-model", nil)
	// Add mock response for rNoHints
	mockClient.responses = append(mockClient.responses, `{"filenames": ["no_hints.txt"]}`)
	// We need useLLM to be true: in renamer.go, useLLM = len(r.hints) > 0 && r.client != nil
	// If r.hints is empty, useLLM is false, so it tests that branch too!
	_, err = rNoHints.Decide(context.Background(), []core.FileEntry{{RootDir: dir, SourcePath: f1}})
	if err != nil {
		t.Fatalf("Decide without hints failed: %v", err)
	}
}
