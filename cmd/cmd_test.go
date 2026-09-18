package cmd

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/electr1fy0/sorta/internal/config"
	"github.com/electr1fy0/sorta/internal/core"
	"github.com/electr1fy0/sorta/internal/ops"
)

func setupTestEnv(t *testing.T) string {
	t.Helper()
	ResetFlags()
	dir := t.TempDir()
	t.Setenv("HOME", dir)
	t.Setenv("SORTA_DIR", filepath.Join(dir, ".sorta"))
	return dir
}

func TestExecute_SuccessAndError(t *testing.T) {
	setupTestEnv(t)

	// 1. Success with help
	rootCmd.SetArgs([]string{"--help"})
	Execute()

	// 2. Error intercepted via osExit
	var exitCode int
	origExit := osExit
	osExit = func(code int) { exitCode = code }
	defer func() { osExit = origExit }()

	rootCmd.SetArgs([]string{"--invalid-flag-xyz"})
	Execute()
	if exitCode != 1 {
		t.Errorf("expected exit code 1, got %d", exitCode)
	}

	if RootCmd() == nil {
		t.Error("expected non-nil RootCmd")
	}
}

func TestVersionCmd(t *testing.T) {
	setupTestEnv(t)
	rootCmd.SetArgs([]string{"version"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("version command failed: %v", err)
	}
}

func TestUpdateCmd_And_CheckForUpdates(t *testing.T) {
	setupTestEnv(t)

	origRunUpdate := runUpdateSelf
	origDetectLatest := runDetectLatest
	origIsTerminal := isTerminalFunc
	defer func() {
		runUpdateSelf = origRunUpdate
		runDetectLatest = origDetectLatest
		isTerminalFunc = origIsTerminal
	}()

	// 1. UpdateSelf error
	runUpdateSelf = func(ctx context.Context, current string) (string, error) {
		return "", errors.New("network error")
	}
	rootCmd.SetArgs([]string{"update"})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected update error, got nil")
	}

	// 2. UpdateSelf already up to date
	runUpdateSelf = func(ctx context.Context, current string) (string, error) {
		return Version, nil
	}
	rootCmd.SetArgs([]string{"update"})
	if err := rootCmd.Execute(); err != nil {
		t.Errorf("unexpected error: %v", err)
	}

	// 2b. UpdateSelf successfully updated to new version
	runUpdateSelf = func(ctx context.Context, current string) (string, error) {
		return "v99.0.0", nil
	}
	rootCmd.SetArgs([]string{"update"})
	if err := rootCmd.Execute(); err != nil {
		t.Errorf("unexpected error: %v", err)
	}

	// 3. CheckForUpdates non-terminal
	isTerminalFunc = func() bool { return false }
	CheckForUpdates()

	// 4. CheckForUpdates terminal, detect error
	isTerminalFunc = func() bool { return true }
	runDetectLatest = func(ctx context.Context, current string) (string, bool, error) {
		return "", false, errors.New("detect error")
	}
	CheckForUpdates()

	// 5. CheckForUpdates terminal, higher version found
	runDetectLatest = func(ctx context.Context, current string) (string, bool, error) {
		return "v99.0.0", true, nil
	}
	CheckForUpdates()
}

func TestLargeCmd(t *testing.T) {
	dir := setupTestEnv(t)
	_ = os.WriteFile(filepath.Join(dir, "a.txt"), []byte("hello"), 0644)

	// Valid dir
	rootCmd.SetArgs([]string{"large", dir})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("large cmd failed: %v", err)
	}

	// Invalid dir
	rootCmd.SetArgs([]string{"large", "/dev/null/impossible"})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected error for invalid dir in large cmd")
	}
}

func TestCheckIgnoreCmd(t *testing.T) {
	dir := setupTestEnv(t)
	_ = os.WriteFile(filepath.Join(dir, ".sortaignore"), []byte("*.bak\n"), 0644)
	bakFile := filepath.Join(dir, "file.bak")
	txtFile := filepath.Join(dir, "file.txt")
	_ = os.WriteFile(bakFile, []byte("1"), 0644)
	_ = os.WriteFile(txtFile, []byte("2"), 0644)

	// 1 arg: path inside current dir
	rootCmd.SetArgs([]string{"check-ignore", bakFile})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("check-ignore 1 arg failed: %v", err)
	}

	// 2 args: dir and path (ignored)
	rootCmd.SetArgs([]string{"check-ignore", dir, "file.bak"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("check-ignore 2 args ignored failed: %v", err)
	}

	// 2 args: dir and path (not ignored)
	rootCmd.SetArgs([]string{"check-ignore", dir, "file.txt"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("check-ignore 2 args not ignored failed: %v", err)
	}

	// Invalid dir
	rootCmd.SetArgs([]string{"check-ignore", "/dev/null/impossible", "file.txt"})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected error for invalid dir in check-ignore")
	}
}

func TestUndoCmd(t *testing.T) {
	dir := setupTestEnv(t)

	// 1. User answers "n" -> cancelled
	cmdStdin = strings.NewReader("n\n")
	rootCmd.SetArgs([]string{"undo", dir})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("undo cancelled failed: %v", err)
	}

	// 2. User answers "y" with no history
	cmdStdin = strings.NewReader("y\n")
	rootCmd.SetArgs([]string{"undo", dir})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("undo no history failed: %v", err)
	}

	// 3. getDir without args reads from stdin
	cmdStdin = strings.NewReader(dir + "\nn\n")
	rootCmd.SetArgs([]string{"undo"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("undo without args failed: %v", err)
	}
}

func TestHistoryCmd(t *testing.T) {
	dir := setupTestEnv(t)

	// 1. Empty history
	rootCmd.SetArgs([]string{"history"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("history empty failed: %v", err)
	}

	// Add transactions to history
	aFile := filepath.Join(dir, "a.txt")
	txAction := core.Transaction{
		ID:    "tx 1",
		TType: core.TAction,
		Operations: []core.FileOperation{{
			File: core.FileEntry{RootDir: dir, SourcePath: aFile},
		}},
	}
	txUndo := core.Transaction{
		ID:    "tx 2",
		TType: core.TUndo,
	}
	_ = ops.LogToHistory(txAction)
	_ = ops.LogToHistory(txUndo)

	// 2. History table
	rootCmd.SetArgs([]string{"history"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("history table failed: %v", err)
	}

	// 3. History oneline
	rootCmd.SetArgs([]string{"history", "--oneline"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("history oneline failed: %v", err)
	}
}

func TestDuplicatesCmd(t *testing.T) {
	dir := setupTestEnv(t)
	f1 := filepath.Join(dir, "f1.txt")
	f2 := filepath.Join(dir, "f2.txt")
	_ = os.WriteFile(f1, []byte("same"), 0644)
	_ = os.WriteFile(f2, []byte("same"), 0644)

	// Dry run duplicate search
	dryRun = true
	rootCmd.SetArgs([]string{"duplicates", dir})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("duplicates dry-run failed: %v", err)
	}

	// Duplicate search with nuke flag and user confirmation "y"
	dryRun = false
	cmdStdin = strings.NewReader("y\n")
	isTerminalFunc = func() bool { return false }
	rootCmd.SetArgs([]string{"duplicates", dir, "--nuke"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("duplicates nuke failed: %v", err)
	}
}

func TestSortCmd(t *testing.T) {
	dir := setupTestEnv(t)
	f := filepath.Join(dir, "doc.pdf")
	_ = os.WriteFile(f, []byte("pdf content"), 0644)

	// 1. Inline sort rules with user confirmation "y"
	cmdStdin = strings.NewReader("y\n")
	isTerminalFunc = func() bool { return false }
	rootCmd.SetArgs([]string{"sort", dir, "--inline", "rules:\n  - folder: PDFs\n    keywords: [.pdf]"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("sort inline failed: %v", err)
	}

	// 2. Sort with config path
	cfgFile := filepath.Join(dir, "custom.cfg")
	_ = os.WriteFile(cfgFile, []byte("rules:\n  - folder: Texts\n    keywords: [txt]\n"), 0644)
	cmdStdin = strings.NewReader("y\n")
	rootCmd.SetArgs([]string{"sort", dir, "--config-path", cfgFile})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("sort config-path failed: %v", err)
	}
}

func TestRenameCmd(t *testing.T) {
	dir := setupTestEnv(t)
	f := filepath.Join(dir, "my_file_name.txt")
	_ = os.WriteFile(f, []byte("content"), 0644)

	// 1. Case transformation only (no LLM required)
	cmdStdin = strings.NewReader("y\n")
	isTerminalFunc = func() bool { return false }
	rootCmd.SetArgs([]string{"rename", dir, "--case", "pascal"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("rename case failed: %v", err)
	}

	// 2. Invalid case error
	rootCmd.SetArgs([]string{"rename", dir, "--case", "invalid-case"})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected error for invalid case in rename")
	}

	// 3. LLM rename without credentials error
	t.Setenv("GROQ_API_KEY", "")
	rootCmd.SetArgs([]string{"rename", dir, "--names", "label"})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected error when GROQ_API_KEY is missing")
	}
}

func TestGoalCmd(t *testing.T) {
	dir := setupTestEnv(t)

	// 1. Missing credentials
	t.Setenv("GROQ_API_KEY", "")
	rootCmd.SetArgs([]string{"agent", dir, "organize files"})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected error when GROQ_API_KEY is missing for goal")
	}

	// 2. Invalid dir
	rootCmd.SetArgs([]string{"agent", "/dev/null/impossible", "goal"})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected error for non-existent dir in goal")
	}
}

func TestConfigCmd_AllSubcommands(t *testing.T) {
	dir := setupTestEnv(t)
	targetDir := filepath.Join(dir, "project")
	_ = os.MkdirAll(targetDir, 0755)

	// 1. config init
	rootCmd.SetArgs([]string{"config", "init", targetDir})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("config init failed: %v", err)
	}

	// config init already initialized error
	rootCmd.SetArgs([]string{"config", "init", targetDir})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected error for already initialized directory")
	}

	// 2. config path
	rootCmd.SetArgs([]string{"config", "path"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("config path failed: %v", err)
	}

	// 3. config list
	rootCmd.SetArgs([]string{"config", "list"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("config list failed: %v", err)
	}

	// 4. config add
	rootCmd.SetArgs([]string{"config", "add", "Code = go, rs, py"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("config add failed: %v", err)
	}

	// config add invalid format
	rootCmd.SetArgs([]string{"config", "add", "invalid_no_equal"})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected error for invalid config add format")
	}

	// 5. config remove
	rootCmd.SetArgs([]string{"config", "remove", "Code"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("config remove failed: %v", err)
	}

	// config remove non-existent rule
	rootCmd.SetArgs([]string{"config", "remove", "NonExistentFolder"})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected error for removing non-existent rule")
	}

	// 6. config edit with mock editor
	t.Setenv("EDITOR", "true")
	rootCmd.SetArgs([]string{"config", "edit"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("config edit failed: %v", err)
	}
}

func TestNameHelpers(t *testing.T) {
	dir := setupTestEnv(t)

	// 1. loadAgentNames with flag names and names file
	namesFile := filepath.Join(dir, "names.txt")
	_ = os.WriteFile(namesFile, []byte("name1\nname2\n\n"), 0644)

	names, err := loadAgentNames([]string{"flagName", " "}, namesFile)
	if err != nil {
		t.Fatalf("loadAgentNames failed: %v", err)
	}
	if len(names) != 3 || names[0] != "flagName" || names[1] != "name1" || names[2] != "name2" {
		t.Errorf("unexpected names: %v", names)
	}

	// Missing names file
	_, err = loadAgentNames(nil, "/dev/null/impossible/names.txt")
	if err == nil {
		t.Error("expected error for non-existent names file")
	}

	// 2. collectAgentNames
	cmdStdin = strings.NewReader("tag1, tag2\n")
	collected, err := collectAgentNames([]string{"Enter tags", " "})
	if err != nil {
		t.Fatalf("collectAgentNames failed: %v", err)
	}
	if len(collected) != 2 || collected[0] != "tag1" || collected[1] != "tag2" {
		t.Errorf("unexpected collected names: %v", collected)
	}
}

func TestCommon_RunSortEdgeCases(t *testing.T) {
	dir := setupTestEnv(t)
	f := filepath.Join(dir, "doc.pdf")
	_ = os.WriteFile(f, []byte("content"), 0644)

	// 1. validateDir errors
	_, err := validateDir("/dev/null/impossible")
	if err == nil {
		t.Error("expected error for non-existent dir")
	}
	_, err = validateDir(f)
	if err == nil {
		t.Error("expected error when path is a file not a dir")
	}

	// 2. runSort user cancels prompt
	isTerminalFunc = func() bool { return false }
	cmdStdin = strings.NewReader("n\n")
	rootCmd.SetArgs([]string{"sort", dir, "--inline", "rules:\n  - folder: PDFs\n    keywords: [.pdf]"})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("runSort user cancelled failed: %v", err)
	}
}

func TestCommon_TUIAndAllOpTypes(t *testing.T) {
	dir := setupTestEnv(t)
	origIsTerminal := isTerminalFunc
	origSelectOps := selectOperations
	defer func() {
		isTerminalFunc = origIsTerminal
		selectOperations = origSelectOps
	}()

	isTerminalFunc = func() bool { return true }

	fMove := filepath.Join(dir, "move.txt")
	fDel := filepath.Join(dir, "del.txt")
	fRen := filepath.Join(dir, "ren.txt")
	fDup := filepath.Join(dir, "dup.txt")
	fSkip := filepath.Join(dir, "skip.txt")
	_ = os.WriteFile(fMove, []byte("1"), 0644)
	_ = os.WriteFile(fDel, []byte("2"), 0644)
	_ = os.WriteFile(fRen, []byte("3"), 0644)
	_ = os.WriteFile(fDup, []byte("4"), 0644)
	_ = os.WriteFile(fSkip, []byte("5"), 0644)

	mockSorter := &mockMultiSorter{dir: dir}

	// 1. TUI cancel
	selectOperations = func(d string, ops []core.FileOperation) ([]core.FileOperation, error) {
		return nil, errors.New("cancelled")
	}
	if err := runSort(dir, mockSorter, nil); err != nil {
		t.Fatalf("unexpected error on TUI cancel: %v", err)
	}

	// 2. TUI none selected
	selectOperations = func(d string, ops []core.FileOperation) ([]core.FileOperation, error) {
		return []core.FileOperation{}, nil
	}
	if err := runSort(dir, mockSorter, nil); err != nil {
		t.Fatalf("unexpected error on TUI none selected: %v", err)
	}

	// 3. TUI success
	selectOperations = func(d string, ops []core.FileOperation) ([]core.FileOperation, error) {
		return ops, nil
	}
	if err := runSort(dir, mockSorter, nil); err != nil {
		t.Fatalf("unexpected error on TUI success: %v", err)
	}

	// 4. No operations needed (DestPath == SourcePath)
	noOpSorter := &mockNoOpSorter{dir: dir}
	if err := runSort(dir, noOpSorter, nil); err != nil {
		t.Fatalf("unexpected error on no ops: %v", err)
	}
}

type mockMultiSorter struct {
	dir string
}

func (m *mockMultiSorter) Decide(ctx context.Context, files []core.FileEntry) ([]core.FileOperation, error) {
	return []core.FileOperation{
		{OpType: core.OpMove, File: core.FileEntry{SourcePath: filepath.Join(m.dir, "move.txt")}, DestPath: filepath.Join(m.dir, "sub", "move.txt")},
		{OpType: core.OpDelete, File: core.FileEntry{SourcePath: filepath.Join(m.dir, "del.txt")}},
		{OpType: core.OpRename, File: core.FileEntry{SourcePath: filepath.Join(m.dir, "ren.txt")}, DestPath: filepath.Join(m.dir, "renamed.txt")},
		{OpType: core.OpDedupe, File: core.FileEntry{SourcePath: filepath.Join(m.dir, "dup.txt")}, DestPath: filepath.Join(m.dir, "dupl", "dup.txt")},
		{OpType: core.OpSkip, File: core.FileEntry{SourcePath: filepath.Join(m.dir, "skip.txt")}, DestPath: filepath.Join(m.dir, "skip.txt")},
	}, nil
}

type mockNoOpSorter struct {
	dir string
}

func (m *mockNoOpSorter) Decide(ctx context.Context, files []core.FileEntry) ([]core.FileOperation, error) {
	return []core.FileOperation{
		{OpType: core.OpMove, File: core.FileEntry{SourcePath: filepath.Join(m.dir, "move.txt")}, DestPath: filepath.Join(m.dir, "move.txt")},
	}, nil
}

func TestSort_NoArgsPrompt(t *testing.T) {
	dir := setupTestEnv(t)
	cmdStdin = strings.NewReader(dir + "\n")
	isTerminalFunc = func() bool { return false }
	rootCmd.SetArgs([]string{"sort", "--inline", "rules:\n  - folder: Sub\n    keywords: [txt]"})
	_ = rootCmd.Execute()

	// Error reading prompt
	cmdStdin = strings.NewReader("")
	rootCmd.SetArgs([]string{"sort"})
	_ = rootCmd.Execute()
}

func TestUndo_NoHistoryAndNoArgs(t *testing.T) {
	dir := setupTestEnv(t)
	// No args prompts for dir, but answers "n"
	cmdStdin = strings.NewReader(dir + "\nn\n")
	rootCmd.SetArgs([]string{"undo"})
	_ = rootCmd.Execute()

	// Answering "y" on empty history
	cmdStdin = strings.NewReader("y\n")
	rootCmd.SetArgs([]string{"undo", dir})
	_ = rootCmd.Execute()
}

func TestHistory_Tabwriter(t *testing.T) {
	dir := setupTestEnv(t)
	f := filepath.Join(dir, "f.txt")
	_ = os.WriteFile(f, []byte("hello"), 0644)
	cmdStdin = strings.NewReader("y\n")
	rootCmd.SetArgs([]string{"sort", dir, "--inline", "rules:\n  - folder: Sub\n    keywords: [txt]"})
	_ = rootCmd.Execute()

	// History without --oneline
	rootCmd.SetArgs([]string{"history"})
	_ = rootCmd.Execute()
}

func TestConfig_EditAndPathAndErrors(t *testing.T) {
	dir := setupTestEnv(t)
	cfgFile := filepath.Join(dir, "myconfig.yaml")
	_ = os.WriteFile(cfgFile, []byte("rules:\n  - folder: Docs\n    keywords: [doc]\n"), 0644)

	// config edit with EDITOR=true
	t.Setenv("EDITOR", "true")
	rootCmd.SetArgs([]string{"config", "edit", "--config-path", cfgFile})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("config edit failed: %v", err)
	}

	// config path with --config-path
	rootCmd.SetArgs([]string{"config", "path", "--config-path", cfgFile})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("config path failed: %v", err)
	}

	// config add with --config-path
	rootCmd.SetArgs([]string{"config", "add", "Images = jpg, png", "--config-path", cfgFile})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("config add with flag failed: %v", err)
	}

	// config remove with --config-path
	rootCmd.SetArgs([]string{"config", "remove", "Images", "--config-path", cfgFile})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("config remove with flag failed: %v", err)
	}

	// config add on non-existent config path
	rootCmd.SetArgs([]string{"config", "add", "Images = jpg", "--config-path", "/dev/null/impossible/cfg"})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected error on non-existent config path")
	}

	// config remove on non-existent config path
	rootCmd.SetArgs([]string{"config", "remove", "Images", "--config-path", "/dev/null/impossible/cfg"})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected error on non-existent config path")
	}
}

func TestCheckIgnore_OneArgAndConfigPath(t *testing.T) {
	dir := setupTestEnv(t)
	cfgFile := filepath.Join(dir, "myconfig.yaml")
	_ = os.WriteFile(cfgFile, []byte("rules:\n  - folder: Docs\n    keywords: [doc]\nignore:\n  - '*.bak'\n"), 0644)

	// 1 arg
	rootCmd.SetArgs([]string{"check-ignore", filepath.Join(dir, "test.bak"), "--config-path", cfgFile})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("check-ignore failed: %v", err)
	}

	// 1 arg not ignored
	rootCmd.SetArgs([]string{"check-ignore", filepath.Join(dir, "test.txt"), "--config-path", cfgFile})
	if err := rootCmd.Execute(); err != nil {
		t.Fatalf("check-ignore failed: %v", err)
	}
}

func TestResolvePath_Tilde(t *testing.T) {
	dir := setupTestEnv(t)
	p, err := resolvePath("~/test")
	if err != nil {
		t.Fatalf("resolvePath failed: %v", err)
	}
	if !strings.HasPrefix(p, dir) {
		t.Errorf("expected path to start with HOME dir, got %s", p)
	}
}

func TestMatcherString(t *testing.T) {
	cases := []struct {
		m    config.TypedMatcher
		want string
	}{
		{m: config.TypedMatcher{Type: config.MatcherRegex, Raw: ".*"}, want: "regex(.*)"},
		{m: config.TypedMatcher{Type: config.MatcherRegex, Raw: ".*", Negate: true}, want: "!regex(.*)"},
		{m: config.TypedMatcher{Type: config.MatcherCatchAll}, want: "*"},
		{m: config.TypedMatcher{Type: config.MatcherExtension, Raw: ".pdf"}, want: ".pdf"},
		{m: config.TypedMatcher{Type: config.MatcherKeyword, Raw: "word", Negate: true}, want: "!word"},
	}
	for _, tc := range cases {
		if got := matcherString(tc.m); got != tc.want {
			t.Errorf("matcherString(%v) = %q, want %q", tc.m, got, tc.want)
		}
	}
}

func TestConfig_InvalidYaml(t *testing.T) {
	dir := setupTestEnv(t)
	badCfg := filepath.Join(dir, "bad.yaml")
	_ = os.WriteFile(badCfg, []byte("invalid: yaml: : :"), 0644)

	rootCmd.SetArgs([]string{"config", "add", "Folder = kw", "--config-path", badCfg})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected unmarshal error on bad config for add")
	}

	rootCmd.SetArgs([]string{"config", "remove", "Folder", "--config-path", badCfg})
	if err := rootCmd.Execute(); err == nil {
		t.Error("expected unmarshal error on bad config for remove")
	}
}
