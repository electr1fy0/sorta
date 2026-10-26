package config

import "testing"

func TestParseTextPreservesLiteralBackslashesFromEditor(t *testing.T) {
	configuration, err := ParseText("rules:\n  - folder: Documents\n    keywords: ['name\\npart']\n")
	if err != nil {
		t.Fatal(err)
	}
	if got := Categorize(*configuration, `name\npart.txt`); got != "Documents" {
		t.Fatalf("literal keyword changed: %q", got)
	}
	if got := Categorize(*configuration, "name\npart.txt"); got != "" {
		t.Fatalf("editor text was reinterpreted as an escaped CLI flag: %q", got)
	}
}

func TestParseTextRejectsMalformedAndEmptyRules(t *testing.T) {
	for _, text := range []string{"", "rules: []", "rules: [", "ignore: [node_modules]"} {
		t.Run(text, func(t *testing.T) {
			if _, err := ParseText(text); err == nil {
				t.Fatalf("invalid config accepted: %q", text)
			}
		})
	}
}
