package plans

import (
	"fmt"
	"path"
	"path/filepath"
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

// ValidateOrganizationRoot keeps the engine's own recovery data out of scans.
// Selecting a holding/staging folder as a new root must not make its records
// ordinary organization candidates.
func ValidateOrganizationRoot(root string) error {
	for _, component := range strings.Split(filepath.ToSlash(filepath.Clean(root)), "/") {
		if strings.EqualFold(component, ".sorta") {
			return &Error{Code: "reserved_root", Message: "Choose the folder containing .sorta; recovery journals and held files cannot be organized as a separate folder"}
		}
	}
	return nil
}
