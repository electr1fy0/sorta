package service

import (
	"path/filepath"
	"testing"
)

func FuzzParseGoalPlan(f *testing.F) {
	f.Add(`{"summary":"No changes","actions":[]}`)
	f.Add(`{"summary":"Move files","actions":[{"kind":"mkdir","mkdir":{"path":"Documents"}}]}`)
	f.Add(`{"summary":"bad","summary":"duplicate","actions":[]}`)
	f.Add(`{"summary":"bad","actions":[],"unknown":true}`)
	f.Add(`{"summary":"bad","actions":[]} trailing`)
	f.Fuzz(func(t *testing.T, raw string) {
		_, _ = parseGoalPlan(raw)
	})
}

func FuzzValidateGeneratedName(f *testing.F) {
	f.Add("document.txt", "renamed.txt")
	f.Add("document.txt", "../outside.txt")
	f.Add("archive.tar.gz", "archive.tar.zip")
	f.Add("", "")
	f.Fuzz(func(t *testing.T, original, candidate string) {
		_ = validateGeneratedName(original, candidate)
	})
}

func FuzzValidateConfigAndRelativePath(f *testing.F) {
	f.Add("rules:\n  - folder: Documents\n    keywords: [.pdf]\n", "config")
	f.Add("rules: [", "../escape")
	f.Add("rules:\n  - folder: .sorta\n    catch_all: true\n", ".sorta/config")
	f.Add("&a [*a]", "nested/config.yml")
	root := filepath.Join(string(filepath.Separator), "sorta-fuzz-root")
	f.Fuzz(func(t *testing.T, configText, configPath string) {
		_, _, _ = validateConfigText(configText)
		resolved, err := resolvePathAgainstRoot(root, configPath)
		if err != nil || filepath.IsAbs(configPath) {
			return
		}
		relative, err := filepath.Rel(root, resolved)
		if err != nil {
			t.Fatalf("Rel(%q, %q): %v", root, resolved, err)
		}
		if relative == ".." || len(relative) >= 3 && relative[:3] == ".."+string(filepath.Separator) {
			t.Fatalf("relative config path escaped root: %q -> %q", configPath, resolved)
		}
	})
}
