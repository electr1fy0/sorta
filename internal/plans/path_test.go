package plans

import (
	"testing"
)

func TestValidateRelativeAcceptsCanonicalPaths(t *testing.T) {
	for _, name := range []string{"folder/file.txt", "résumé/notes.md", ".sorta/holding/plan/file.bin"} {
		if err := ValidateRelative(name); err != nil {
			t.Errorf("ValidateRelative(%q) = %v", name, err)
		}
	}
}

func TestValidateRelativeRejectsEscapesAndNonCanonicalPaths(t *testing.T) {
	for _, name := range []string{"", ".", "..", "../outside", "folder/../../outside", "folder/./file", "folder//file", "/absolute/file", `folder\\file`, "bad\x00name"} {
		if err := ValidateRelative(name); err == nil {
			t.Errorf("ValidateRelative(%q) accepted an unsafe path", name)
		} else if !IsCode(err, "invalid_path") {
			t.Errorf("ValidateRelative(%q) error code = %v", name, err)
		}
	}
}
