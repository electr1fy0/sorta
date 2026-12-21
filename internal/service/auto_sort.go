package service

import (
	"context"
	"path/filepath"
	"strings"

	"github.com/electr1fy0/sorta/internal/plans"
)

// Arrivals are observations from a directory watcher, never proposed destinations.
type Arrivals struct {
	Root   string                       `json:"root"`
	Device uint64                       `json:"device"`
	Inode  uint64                       `json:"inode"`
	Files  map[string]plans.Fingerprint `json:"files"`
}

func (s *Service) AutoSort(ctx context.Context, a Arrivals) (int, error) {
	if !filepath.IsAbs(a.Root) || a.Inode == 0 || len(a.Files) == 0 || len(a.Files) > 100 {
		return 0, &plans.Error{Code: "invalid_request", Message: "Expected a watched folder and up to 100 file observations."}
	}
	eligible := make(map[string]plans.Fingerprint)
	for name, fp := range a.Files {
		if plans.ValidateRelative(name) != nil || filepath.Base(name) != name || fp.Inode == 0 || fp.Device != a.Device {
			return 0, &plans.Error{Code: "invalid_request", Message: "Expected a top-level file in the watched folder."}
		}
		if strings.HasPrefix(name, ".") || strings.HasSuffix(name, "~") {
			continue
		}
		switch strings.ToLower(filepath.Ext(name)) {
		case ".tmp", ".part", ".partial", ".crdownload", ".download", ".icloud":
			continue
		}
		eligible[name] = fp
	}
	// Undo and manual renames can also produce arrivals. Leave them in place.
	records, err := s.History(ctx, a.Root)
	if err != nil {
		return 0, err
	}
	for _, record := range records {
		for _, op := range record.Operations {
			if fp, ok := eligible[op.Destination]; ok && fp.Inode == op.Fingerprint.Inode && fp.Device == op.Fingerprint.Device {
				delete(eligible, op.Destination)
			}
		}
	}
	if len(eligible) == 0 {
		return 0, nil
	}
	plan, err := s.Plan(ctx, Request{Root: a.Root, Mode: "rules", RecurseLevelSet: true, arrivals: eligible}, nil)
	if err != nil {
		return 0, err
	}
	if plan.RootFingerprint.Device != a.Device || plan.RootFingerprint.Inode != a.Inode {
		return 0, &plans.Error{Code: "folder_changed", Message: "The watched folder was replaced."}
	}
	var ids []string
	moved := 0
	for _, op := range plan.Operations {
		if op.Kind != plans.KindMkdir {
			fp := op.Fingerprint
			fp.SHA256 = ""
			expected, ok := eligible[op.Source]
			if op.Kind != plans.KindMove || !ok || expected != fp {
				return 0, &plans.Error{Code: "file_changed", Message: "A new file changed during sorting."}
			}
			moved++
		}
		ids = append(ids, op.ID)
	}
	if moved == 0 {
		return 0, nil
	}
	if _, err = s.Apply(ctx, plan.ID, ids, "watch-"+plan.ID, nil); err != nil {
		return 0, err
	}
	return moved, nil
}
