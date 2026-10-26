package service

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"strings"

	"github.com/electr1fy0/sorta/internal/plans"
	"github.com/electr1fy0/sorta/internal/transactions"
	"github.com/electr1fy0/sorta/templates"
)

func (s *Service) SaveConfig(ctx context.Context, root, path, text, expectedRevision string) (ConfigDocument, error) {
	if err := ctx.Err(); err != nil {
		return ConfigDocument{}, err
	}
	canonical, err := canonicalRoot(root)
	if err != nil {
		return ConfigDocument{}, err
	}
	data, warnings, err := validateConfigText(text)
	if err != nil {
		return ConfigDocument{}, err
	}
	if err := ctx.Err(); err != nil {
		return ConfigDocument{}, err
	}
	target := path
	if target == "" {
		target = filepath.Join(canonical, ".sorta", "config")
	} else {
		target, err = resolvePathAgainstRoot(canonical, target)
		if err != nil {
			return ConfigDocument{}, err
		}
	}
	var document ConfigDocument
	err = s.tx.WithMutationLock(ctx, func() error {
		document, err = s.saveConfigUnderLock(ctx, canonical, target, text, data, warnings, expectedRevision)
		return err
	})
	if err != nil {
		return ConfigDocument{}, err
	}
	return document, nil
}

func (s *Service) saveConfigUnderLock(ctx context.Context, root, target, text string, data []byte, warnings []string, expectedRevision string) (ConfigDocument, error) {
	if err := ensureConfigTargetSafe(root, target); err != nil {
		return ConfigDocument{}, err
	}
	ioRoot, rel, err := configIOPath(root, target)
	if err != nil {
		return ConfigDocument{}, err
	}
	mode := os.FileMode(0644)
	current, currentMode, readErr := transactions.ReadRelativeFile(ctx, ioRoot, rel, 1<<20)
	exists := readErr == nil
	if readErr != nil && !errors.Is(readErr, os.ErrNotExist) {
		return ConfigDocument{}, readErr
	}
	if exists && currentMode.Perm() != 0 {
		mode = currentMode.Perm()
	}
	checkRevision := func(current []byte, exists bool) error {
		if exists {
			if expectedRevision == "" || revision(current) != expectedRevision {
				return &plans.Error{Code: "config_revision_conflict", Message: "config changed since it was loaded; reload and review the newer text", RecoveryAction: "reload_config"}
			}
			return nil
		}
		builtinRevision := revision([]byte(templates.DefaultConfig))
		if expectedRevision != "" && expectedRevision != builtinRevision {
			return &plans.Error{Code: "config_revision_conflict", Message: "config was removed or replaced since it was loaded; reload before saving", RecoveryAction: "reload_config"}
		}
		return nil
	}
	if err := checkRevision(current, exists); err != nil {
		return ConfigDocument{}, err
	}
	if err := transactions.WriteRelativeFile(ctx, ioRoot, rel, data, mode, checkRevision); err != nil {
		return ConfigDocument{}, err
	}
	return ConfigDocument{Path: target, Text: text, Revision: revision(data), Warnings: warnings}, nil
}

// configIOPath anchors root-local project configs at the selected root. For a
// deliberately selected external path, it resolves the existing parent and
// uses that canonical directory as the rooted-I/O boundary.
func configIOPath(root, target string) (string, string, error) {
	rel, err := filepath.Rel(root, target)
	if err == nil && rel != "." && rel != ".." && !strings.HasPrefix(rel, ".."+string(filepath.Separator)) && !filepath.IsAbs(rel) {
		return root, filepath.ToSlash(rel), nil
	}
	if !filepath.IsAbs(target) {
		return "", "", &plans.Error{Code: "config_path_escape", Message: "relative config path escapes the selected root"}
	}
	leaf := filepath.Base(target)
	if leaf == "." || leaf == string(filepath.Separator) || leaf == "" {
		return "", "", &plans.Error{Code: "config_path_invalid", Message: "config path must name a file"}
	}
	parent := filepath.Dir(target)
	var missing []string
	for {
		info, statErr := os.Lstat(parent)
		if statErr == nil {
			if !info.IsDir() && info.Mode()&os.ModeSymlink == 0 {
				return "", "", &plans.Error{Code: "config_path_invalid", Message: "config parent is not a directory"}
			}
			canonicalParent, evalErr := filepath.EvalSymlinks(parent)
			if evalErr != nil {
				return "", "", evalErr
			}
			resolvedInfo, statErr := os.Stat(canonicalParent)
			if statErr != nil {
				return "", "", statErr
			}
			if !resolvedInfo.IsDir() {
				return "", "", &plans.Error{Code: "config_path_invalid", Message: "config parent is not a directory"}
			}
			parts := append(missing, leaf)
			ioRel := filepath.ToSlash(filepath.Join(parts...))
			if err := plans.ValidateRelative(ioRel); err != nil {
				return "", "", &plans.Error{Code: "config_path_invalid", Message: "config path is not a safe relative file path"}
			}
			return canonicalParent, ioRel, nil
		}
		if !errors.Is(statErr, os.ErrNotExist) {
			return "", "", statErr
		}
		part := filepath.Base(parent)
		if part == "." || part == string(filepath.Separator) || part == "" {
			return "", "", statErr
		}
		missing = append([]string{part}, missing...)
		next := filepath.Dir(parent)
		if next == parent {
			return "", "", statErr
		}
		parent = next
	}
}

func ensureConfigTargetSafe(root, target string) error {
	rel, err := filepath.Rel(root, target)
	if err != nil {
		return err
	}
	if rel == "." || rel == ".." || strings.HasPrefix(rel, ".."+string(filepath.Separator)) || filepath.IsAbs(rel) {
		if filepath.IsAbs(target) {
			return nil // Explicit absolute global or user-selected external config.
		}
		return &plans.Error{Code: "config_path_escape", Message: "relative config path escapes the selected root"}
	}
	return ensureProjectConfigContained(root, target)
}
