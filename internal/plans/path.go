package plans

import (
	"fmt"
	"path"
	"strings"
)

// ValidateRelative rejects paths that are not canonical root-relative paths.
// Plan paths always use slash separators so persisted plans have identical
// meaning on macOS and Linux.
func ValidateRelative(name string) error {
	if name == "" {
		return &Error{Code: "invalid_path", Message: "path cannot be empty"}
	}
	if strings.ContainsRune(name, '\x00') {
		return &Error{Code: "invalid_path", Message: "path contains a NUL byte"}
	}
	if strings.Contains(name, `\`) {
		return &Error{Code: "invalid_path", Message: fmt.Sprintf("path %q must use slash separators", name)}
	}
	if strings.HasPrefix(name, "/") || path.IsAbs(name) {
		return &Error{Code: "invalid_path", Message: fmt.Sprintf("path %q must be relative", name)}
	}
	clean := path.Clean(name)
	if clean == "." || clean == ".." || strings.HasPrefix(clean, "../") {
		return &Error{Code: "invalid_path", Message: fmt.Sprintf("path %q escapes the selected root", name)}
	}
	if clean != name {
		return &Error{Code: "invalid_path", Message: fmt.Sprintf("path %q is not canonical", name)}
	}
	return nil
}
