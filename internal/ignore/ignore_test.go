package ignore

import (
	"os"
	"path/filepath"
	"testing"
)

func TestMatchesPattern(t *testing.T) {
	tests := []struct {
		pattern string
		rel     string
		name    string
		isDir   bool
		want    bool
	}{
		{"*.txt", "file.txt", "file.txt", false, true},
		{"*.txt", "file.go", "file.go", false, false},
		{"build", "build", "build", true, true},
		{"build", "build/output.o", "output.o", true, false},
		{"/absolute/path", "absolute/path", "path", false, true},
		{"dir/file", "dir/file", "file", false, true},
		{"", "anything", "anything", false, false},
	}
	for _, tc := range tests {
		got := matchesPattern(tc.pattern, tc.rel, tc.name, tc.isDir)
		if got != tc.want {
			t.Errorf("matchesPattern(%q, %q, %q, %v) = %v, want %v",
				tc.pattern, tc.rel, tc.name, tc.isDir, got, tc.want)
		}
	}
}

func TestDedupeRules(t *testing.T) {
	rules := []IgnoreRule{
		{Pattern: "*.bak", Source: "file1"},
		{Pattern: "*.bak", Source: "file1"},
		{Pattern: "*.tmp", Source: "file2"},
	}
	deduped := dedupeRules(rules)
	if len(deduped) != 2 {
		t.Errorf("expected 2 rules after dedup, got %d", len(deduped))
	}
}

func TestSanitizeInlinePatterns(t *testing.T) {
	patterns := []string{" *.bak ", "", "temp/"}
	result := sanitizeInlinePatterns(patterns)
	if len(result) != 2 {
		t.Fatalf("expected 2 patterns, got %d", len(result))
	}
	if result[0].Pattern != "*.bak" || result[0].Source != "config" {
		t.Errorf("unexpected first rule: %+v", result[0])
	}
	if result[1].Pattern != "temp" || result[1].Source != "config" {
		t.Errorf("unexpected second rule: %+v", result[1])
	}
}

func TestIgnoreMatcher(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, ".sortaignore"), []byte("*.bak\nsecret/\n"), 0644); err != nil {
		t.Fatal(err)
	}

	m, err := LoadIgnoreMatcher(dir, []string{"*.tmp"})
	if err != nil {
		t.Fatal(err)
	}

	testCases := []struct {
		path  string
		isDir bool
		want  bool
	}{
		{filepath.Join(dir, "file.txt"), false, false},
		{filepath.Join(dir, "file.bak"), false, true},
		{filepath.Join(dir, "file.tmp"), false, true},
		{filepath.Join(dir, "secret"), true, true},
	}
	for _, tc := range testCases {
		got := m.Match(dir, tc.path, tc.isDir)
		if got != tc.want {
			t.Errorf("Match(%q, isDir=%v) = %v, want %v", tc.path, tc.isDir, got, tc.want)
		}
	}
}

func TestIgnoreMatcherExplain(t *testing.T) {
	m := &IgnoreMatcher{
		rules: []IgnoreRule{
			{Pattern: "*.bak", Source: "test"},
		},
	}
	rule, ok := m.Explain("/root", "/root/file.bak", false)
	if !ok {
		t.Fatal("expected match")
	}
	if rule.Pattern != "*.bak" {
		t.Errorf("expected pattern *.bak, got %q", rule.Pattern)
	}

	_, ok = m.Explain("/root", "/root/file.txt", false)
	if ok {
		t.Error("expected no match")
	}
}

func TestNilIgnoreMatcher(t *testing.T) {
	var m *IgnoreMatcher
	if m.Match("/root", "/root/file.txt", false) {
		t.Error("nil matcher should not match")
	}

	// Empty rules Explain
	mEmpty := &IgnoreMatcher{}
	if _, ok := mEmpty.Explain("/root", "/root/file.txt", false); ok {
		t.Error("empty matcher should not explain")
	}

	// rel == "."
	mValid := &IgnoreMatcher{rules: []IgnoreRule{{Pattern: "pat"}}}
	if _, ok := mValid.Explain("/root", "/root", true); ok {
		t.Error("rel == '.' should not match")
	}
}

func TestReadIgnoreFile_CommentsAndMissing(t *testing.T) {
	dir := t.TempDir()
	f := filepath.Join(dir, "test.ignore")
	content := "# comment line\n// another comment\n\n  *.log  \nvalid_rule/\n"
	_ = os.WriteFile(f, []byte(content), 0644)

	rules, err := readIgnoreFile(f)
	if err != nil {
		t.Fatalf("readIgnoreFile failed: %v", err)
	}
	if len(rules) != 2 || rules[0].Pattern != "*.log" || rules[1].Pattern != "valid_rule" {
		t.Errorf("unexpected rules: %+v", rules)
	}

	// Missing file -> returns nil, nil
	missingRules, err := readIgnoreFile(filepath.Join(dir, "missing.ignore"))
	if err != nil || missingRules != nil {
		t.Errorf("expected (nil, nil) for missing file, got (%v, %v)", missingRules, err)
	}
}

func TestLoadIgnoreMatcher_WithGlobalAndSortaIgnore(t *testing.T) {
	home := t.TempDir()
	t.Setenv("SORTA_DIR", home)
	dir := t.TempDir()

	// local .sorta/ignore
	localSorta := filepath.Join(dir, ".sorta")
	_ = os.MkdirAll(localSorta, 0755)
	_ = os.WriteFile(filepath.Join(localSorta, "ignore"), []byte("local_sorta\n"), 0644)

	// global ignore
	_ = os.WriteFile(filepath.Join(home, "ignore"), []byte("global_sorta\n"), 0644)

	m, err := LoadIgnoreMatcher(dir, nil)
	if err != nil {
		t.Fatalf("LoadIgnoreMatcher failed: %v", err)
	}
	if !m.Match(dir, filepath.Join(dir, "local_sorta"), false) {
		t.Error("expected local_sorta to match")
	}
	if !m.Match(dir, filepath.Join(dir, "global_sorta"), false) {
		t.Error("expected global_sorta to match")
	}
}
