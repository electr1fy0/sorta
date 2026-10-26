package service

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"github.com/electr1fy0/sorta/internal/config"
	"github.com/electr1fy0/sorta/internal/core"
	"github.com/electr1fy0/sorta/internal/hash"
	"github.com/electr1fy0/sorta/internal/ignore"
	"github.com/electr1fy0/sorta/internal/plans"
	"github.com/electr1fy0/sorta/internal/transactions"
	"github.com/electr1fy0/sorta/templates"
	"gopkg.in/yaml.v3"
)

const (
	defaultPlanTTL  = 30 * time.Minute
	maxStoredPlans  = 32
	maxPageSize     = 500
	defaultPageSize = 200
	defaultRecurse  = 1 << 10
)

type storedPlan struct {
	plan      plans.Plan
	expiresAt time.Time
}

type continuation struct {
	request         Request
	rootFingerprint plans.Fingerprint
	questions       []string
	turn            int
	expiresAt       time.Time
	inFlight        bool
}

type fileRecord struct {
	rel  string
	abs  string
	info os.FileInfo
	fp   plans.Fingerprint
}

type scanResult struct {
	files           []fileRecord
	warnings        []string
	omittedWarnings int
}

func newService(options Options) *Service {
	if options.DataDir == "" {
		if p, err := core.GetSortaDir(); err == nil {
			options.DataDir = p
		}
	}
	if options.GlobalConfigPath == "" && options.DataDir != "" {
		options.GlobalConfigPath = filepath.Join(options.DataDir, "config")
	}
	if options.CacheDir == "" && options.DataDir != "" {
		options.CacheDir = filepath.Join(options.DataDir, "cache")
	}
	return &Service{
		options:     options,
		tx:          transactions.New(options.DataDir),
		plans:       make(map[string]storedPlan),
		pending:     make(map[string]continuation),
		hashContent: snapshotContent,
	}
}

func (s *Service) duplicateHashCache() (*hash.HashCache, error) {
	s.cacheMu.Lock()
	defer s.cacheMu.Unlock()
	if s.cacheLoaded {
		return s.hashCache, nil
	}
	s.cacheLoaded = true
	if s.options.CacheDir == "" {
		return nil, nil
	}
	cache, err := hash.LoadHashCacheAt(s.options.CacheDir)
	if err != nil {
		return nil, err
	}
	s.hashCache = cache
	return cache, nil
}

func (s *Service) putPlan(plan plans.Plan) {
	now := time.Now()
	s.mu.Lock()
	defer s.mu.Unlock()
	s.expirePlansLocked(now)
	if _, exists := s.plans[plan.ID]; !exists && len(s.plans) >= maxStoredPlans {
		oldestID := ""
		var oldest time.Time
		for id, item := range s.plans {
			if oldestID == "" || item.expiresAt.Before(oldest) {
				oldestID, oldest = id, item.expiresAt
			}
		}
		delete(s.plans, oldestID)
		delete(s.pending, oldestID)
	}
	s.plans[plan.ID] = storedPlan{plan: clonePlan(plan), expiresAt: now.Add(defaultPlanTTL)}
}

func (s *Service) getPlan(id string) (plans.Plan, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.expirePlansLocked(time.Now())
	item, ok := s.plans[id]
	if !ok {
		return plans.Plan{}, &plans.Error{Code: "plan_not_found", Message: "plan was not found or has expired", RecoveryAction: "analyze_again"}
	}
	return clonePlan(item.plan), nil
}

func (s *Service) validateCompiledPlan(ctx context.Context, plan plans.Plan) error {
	selected := make([]string, len(plan.Operations))
	for i, operation := range plan.Operations {
		selected[i] = operation.ID
	}
	_, err := s.tx.Validate(ctx, plan, selected)
	return err
}

func (s *Service) expirePlansLocked(now time.Time) {
	for id, item := range s.plans {
		if now.After(item.expiresAt) {
			delete(s.plans, id)
			delete(s.pending, id)
		}
	}
	for id, item := range s.pending {
		if now.After(item.expiresAt) {
			delete(s.pending, id)
		}
	}
}

func (s *Service) operations(id string, cursor, limit int) (OperationPage, error) {
	if cursor < 0 {
		return OperationPage{}, &plans.Error{Code: "invalid_cursor", Message: "cursor cannot be negative"}
	}
	if limit <= 0 {
		limit = defaultPageSize
	}
	if limit > maxPageSize {
		limit = maxPageSize
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.expirePlansLocked(time.Now())
	item, ok := s.plans[id]
	if !ok {
		return OperationPage{}, &plans.Error{Code: "plan_not_found", Message: "plan was not found or has expired", RecoveryAction: "analyze_again"}
	}
	total := len(item.plan.Operations)
	if cursor > total {
		return OperationPage{}, &plans.Error{Code: "invalid_cursor", Message: "cursor exceeds operation count"}
	}
	end := min(total, cursor+limit)
	ops := make([]plans.Operation, end-cursor)
	for i := cursor; i < end; i++ {
		ops[i-cursor] = cloneOperation(item.plan.Operations[i])
	}
	return OperationPage{Operations: ops, NextCursor: end, Total: total}, nil
}

func cloneOperation(in plans.Operation) plans.Operation {
	out := in
	out.DependsOn = append([]string(nil), in.DependsOn...)
	return out
}

func clonePlan(in plans.Plan) plans.Plan {
	out := in
	out.Operations = append([]plans.Operation{}, in.Operations...)
	for i := range out.Operations {
		out.Operations[i] = cloneOperation(in.Operations[i])
	}
	out.Warnings = append([]string(nil), in.Warnings...)
	out.Questions = append([]string(nil), in.Questions...)
	out.DuplicateGroups = append([]plans.DuplicateGroup{}, in.DuplicateGroups...)
	for i := range out.DuplicateGroups {
		out.DuplicateGroups[i].Members = append([]string(nil), in.DuplicateGroups[i].Members...)
		if in.DuplicateGroups[i].Fingerprints != nil {
			out.DuplicateGroups[i].Fingerprints = make(map[string]plans.Fingerprint, len(in.DuplicateGroups[i].Fingerprints))
			for path, fingerprint := range in.DuplicateGroups[i].Fingerprints {
				out.DuplicateGroups[i].Fingerprints[path] = fingerprint
			}
		}
	}
	return out
}

func cloneRequest(in Request) Request {
	out := in
	out.Hints = append([]string(nil), in.Hints...)
	out.Ignore = append([]string(nil), in.Ignore...)
	out.Answers = append([]string(nil), in.Answers...)
	if in.Keepers != nil {
		out.Keepers = make(map[string]string, len(in.Keepers))
		for group, keeper := range in.Keepers {
			out.Keepers[group] = keeper
		}
	}
	return out
}

func (s *Service) validate(ctx context.Context, id string, selected []string) ([]plans.Operation, error) {
	plan, err := s.getPlan(id)
	if err != nil {
		return nil, err
	}
	return s.tx.Validate(ctx, plan, selected)
}

func (s *Service) Apply(ctx context.Context, id string, selected []string, key string, sink ProgressSink) (transactions.Record, error) {
	if strings.TrimSpace(key) == "" || len(key) > 128 {
		return transactions.Record{}, &plans.Error{Code: "invalid_idempotency_key", Message: "an idempotency key between 1 and 128 bytes is required"}
	}
	plan, err := s.getPlan(id)
	if err != nil {
		return transactions.Record{}, err
	}
	return s.tx.Apply(ctx, plan, selected, key, func(progress plans.Progress) {
		if sink != nil {
			sink(progress)
		}
	})
}

func (s *Service) History(ctx context.Context, root string) ([]transactions.Record, error) {
	canonical, err := canonicalRoot(root)
	if err != nil {
		return nil, err
	}
	return s.tx.History(ctx, canonical)
}

func (s *Service) PlanUndo(ctx context.Context, root, id string) (plans.Plan, error) {
	canonical, err := canonicalRoot(root)
	if err != nil {
		return plans.Plan{}, err
	}
	plan, err := s.tx.UndoPlan(ctx, canonical, id)
	if err != nil {
		return plans.Plan{}, err
	}
	if err := s.validateCompiledPlan(ctx, plan); err != nil {
		return plans.Plan{}, err
	}
	s.putPlan(plan)
	return clonePlan(plan), nil
}

func (s *Service) Inspect(ctx context.Context, root string) ([]transactions.Record, error) {
	canonical, err := canonicalRoot(root)
	if err != nil {
		return nil, err
	}
	return s.tx.Inspect(ctx, canonical)
}

func (s *Service) Recover(ctx context.Context, root string, sink ProgressSink) ([]transactions.Record, error) {
	canonical, err := canonicalRoot(root)
	if err != nil {
		return nil, err
	}
	return s.tx.Recover(ctx, canonical, func(progress plans.Progress) {
		if sink != nil {
			sink(progress)
		}
	})
}

func (s *Service) Config(ctx context.Context, root, path string) (ConfigDocument, error) {
	if err := ctx.Err(); err != nil {
		return ConfigDocument{}, err
	}
	canonical, err := canonicalRoot(root)
	if err != nil {
		return ConfigDocument{}, err
	}
	doc, _, err := s.loadConfig(ctx, canonical, path)
	return doc, err
}

func (s *Service) ValidateConfig(ctx context.Context, text string) (ConfigDocument, error) {
	if err := ctx.Err(); err != nil {
		return ConfigDocument{}, err
	}
	data, warnings, err := validateConfigText(text)
	if err != nil {
		return ConfigDocument{}, err
	}
	return ConfigDocument{Text: text, Revision: revision(data), Warnings: warnings}, nil
}

func validateConfigText(text string) ([]byte, []string, error) {
	data := []byte(text)
	var strict struct {
		Rules []struct {
			Folder   string   `yaml:"folder"`
			Keywords []string `yaml:"keywords,omitempty"`
			Regex    []string `yaml:"regex,omitempty"`
			Priority int      `yaml:"priority,omitempty"`
			Match    string   `yaml:"match,omitempty"`
			CatchAll bool     `yaml:"catch_all,omitempty"`
		} `yaml:"rules"`
		Ignore []string `yaml:"ignore,omitempty"`
	}
	decoder := yaml.NewDecoder(strings.NewReader(text))
	decoder.KnownFields(true)
	var warnings []string
	if err := decoder.Decode(&strict); err != nil {
		warnings = append(warnings, "Config contains fields outside the supported editor schema; original text will be preserved")
	}
	cfg, err := config.ParseText(text)
	if err != nil {
		return nil, nil, err
	}
	warnings = append(warnings, cfg.Warnings...)
	return data, cleanWarnings(warnings), nil
}

func revision(data []byte) string {
	sum := sha256.Sum256(data)
	return "sha256:" + hex.EncodeToString(sum[:])
}

func canonicalRoot(root string) (string, error) {
	if strings.TrimSpace(root) == "" {
		return "", &plans.Error{Code: "invalid_root", Message: "root directory is required"}
	}
	abs, err := filepath.Abs(root)
	if err != nil {
		return "", err
	}
	canonical, err := filepath.EvalSymlinks(abs)
	if err != nil {
		return "", fmt.Errorf("cannot resolve root: %w", err)
	}
	if err := plans.ValidateOrganizationRoot(canonical); err != nil {
		return "", err
	}
	info, err := os.Stat(canonical)
	if err != nil {
		return "", err
	}
	if !info.IsDir() {
		return "", &plans.Error{Code: "invalid_root", Message: "selected root is not a directory"}
	}
	return filepath.Clean(canonical), nil
}

func newID() (string, error) {
	var raw [16]byte
	if _, err := rand.Read(raw[:]); err != nil {
		return "", err
	}
	raw[6] = (raw[6] & 0x0f) | 0x40
	raw[8] = (raw[8] & 0x3f) | 0x80
	return fmt.Sprintf("%x-%x-%x-%x-%x", raw[0:4], raw[4:6], raw[6:8], raw[8:10], raw[10:16]), nil
}

func sendProgress(sink ProgressSink, progress plans.Progress) {
	if sink != nil {
		sink(progress)
	}
}

func (s *Service) loadConfig(ctx context.Context, root, explicit string) (ConfigDocument, *config.ConfigData, error) {
	if err := ctx.Err(); err != nil {
		return ConfigDocument{}, nil, err
	}
	path, isBuiltin, err := s.resolveConfigPath(root, explicit)
	if err != nil {
		return ConfigDocument{}, nil, err
	}
	var text string
	if isBuiltin {
		text = templates.DefaultConfig
	} else {
		ioRoot, rel, pathErr := configIOPath(root, path)
		if pathErr != nil {
			return ConfigDocument{}, nil, pathErr
		}
		data, _, readErr := transactions.ReadRelativeFile(ctx, ioRoot, rel, 1<<20)
		if readErr != nil {
			return ConfigDocument{}, nil, readErr
		}
		text = string(data)
	}
	_, unsupportedWarnings, err := validateConfigText(text)
	if err != nil {
		return ConfigDocument{}, nil, err
	}
	cfg, err := config.ParseText(text)
	if err != nil {
		return ConfigDocument{}, nil, err
	}
	docPath := path
	if isBuiltin {
		docPath = ""
	}
	warnings := append([]string(nil), cfg.Warnings...)
	warnings = append(warnings, unsupportedWarnings...)
	return ConfigDocument{Path: docPath, Text: text, Revision: revision([]byte(text)), Warnings: cleanWarnings(warnings)}, cfg, nil
}

func (s *Service) resolveConfigPath(root, explicit string) (string, bool, error) {
	if explicit != "" {
		p, err := resolvePathAgainstRoot(root, explicit)
		if err == nil {
			if containmentErr := ensureConfigTargetSafe(root, p); containmentErr != nil {
				return "", false, containmentErr
			}
		}
		return p, false, err
	}
	projectPath := filepath.Join(root, ".sorta", "config")
	if _, err := os.Lstat(projectPath); err == nil {
		if err := ensureProjectConfigContained(root, projectPath); err != nil {
			return "", false, err
		}
		return projectPath, false, nil
	} else if !errors.Is(err, os.ErrNotExist) {
		return "", false, err
	}
	if s.options.GlobalConfigPath != "" {
		globalPath, err := filepath.Abs(s.options.GlobalConfigPath)
		if err != nil {
			return "", false, err
		}
		if _, err := os.Lstat(globalPath); err == nil {
			return filepath.Clean(globalPath), false, nil
		} else if !errors.Is(err, os.ErrNotExist) {
			return "", false, err
		}
	}
	return "", true, nil
}

func resolvePathAgainstRoot(root, path string) (string, error) {
	if !filepath.IsAbs(path) {
		path = filepath.Clean(path)
		if path == ".." || strings.HasPrefix(path, ".."+string(filepath.Separator)) {
			return "", &plans.Error{Code: "config_path_escape", Message: "relative config path escapes the selected root"}
		}
		path = filepath.Join(root, path)
	}
	abs, err := filepath.Abs(path)
	if err != nil {
		return "", err
	}
	abs = filepath.Clean(abs)
	return abs, nil
}

func ensureProjectConfigContained(root, path string) error {
	rel, err := filepath.Rel(root, path)
	if err != nil || rel == ".." || strings.HasPrefix(rel, ".."+string(filepath.Separator)) || filepath.IsAbs(rel) {
		return &plans.Error{Code: "config_path_escape", Message: "project config resolves outside the selected root"}
	}
	current := root
	parts := strings.Split(rel, string(filepath.Separator))
	for i, part := range parts {
		current = filepath.Join(current, part)
		info, err := os.Lstat(current)
		if errors.Is(err, os.ErrNotExist) {
			continue
		}
		if err != nil {
			return err
		}
		if info.Mode()&os.ModeSymlink != 0 {
			return &plans.Error{Code: "config_path_escape", Message: "project config path contains a symbolic link"}
		}
		if i < len(parts)-1 && !info.IsDir() {
			return &plans.Error{Code: "config_path_invalid", Message: "project config parent is not a directory"}
		}
	}
	return nil
}

func regularFile(info os.FileInfo) bool { return info.Mode().IsRegular() }

func cleanWarnings(warnings []string) []string {
	sort.Strings(warnings)
	out := warnings[:0]
	for _, warning := range warnings {
		if warning == "" || (len(out) > 0 && out[len(out)-1] == warning) {
			continue
		}
		out = append(out, warning)
	}
	return out
}

func unsupportedPath(name string, isDir bool) bool {
	if isDir {
		switch strings.ToLower(filepath.Ext(name)) {
		case ".app", ".photoslibrary", ".framework", ".bundle", ".pkg", ".xcodeproj", ".xcworkspace", ".playground", ".rtfd", ".logicx", ".pages", ".numbers", ".key", ".sparsebundle":
			return true
		}
	}
	lower := strings.ToLower(name)
	return strings.HasSuffix(lower, ".icloud") || strings.HasSuffix(lower, ".download")
}

func (s *Service) scan(ctx context.Context, root string, recurseLevel int, matcher *ignore.IgnoreMatcher, sink ProgressSink) (scanResult, error) {
	result := scanResult{files: make([]fileRecord, 0, 128)}
	rootInfo, err := os.Lstat(root)
	if err != nil {
		return result, err
	}
	rootFP, err := plans.Snapshot(root, false)
	if err != nil {
		return result, err
	}
	seenDirs := make(map[[2]uint64]struct{})
	var walk func(string, string, os.FileInfo, int) error
	walk = func(dirAbs, relDir string, known os.FileInfo, depth int) error {
		if err := ctx.Err(); err != nil {
			return err
		}
		if !known.IsDir() || known.Mode()&os.ModeSymlink != 0 {
			return nil
		}
		if info, statErr := os.Lstat(dirAbs); statErr != nil {
			return statErr
		} else if info.Mode()&os.ModeSymlink != 0 || !os.SameFile(info, known) {
			addScanWarning(&result, fmt.Sprintf("Skipped directory that changed during scan: %s", relDir))
			return nil
		}
		fp, err := plans.Snapshot(dirAbs, false)
		if err != nil {
			return err
		}
		if fp.Device != rootFP.Device {
			if relDir != "." {
				addScanWarning(&result, fmt.Sprintf("Skipped nested volume: %s", relDir))
			}
			return nil
		}
		identity := [2]uint64{fp.Device, fp.Inode}
		if fp.Inode != 0 {
			if _, ok := seenDirs[identity]; ok {
				addScanWarning(&result, fmt.Sprintf("Skipped repeated directory identity: %s", relDir))
				return nil
			}
			seenDirs[identity] = struct{}{}
		}
		opened, err := os.Open(dirAbs)
		if err != nil {
			return err
		}
		openedInfo, err := opened.Stat()
		if err != nil {
			_ = opened.Close()
			return err
		}
		if !os.SameFile(known, openedInfo) {
			_ = opened.Close()
			addScanWarning(&result, fmt.Sprintf("Skipped directory replaced during scan: %s", relDir))
			return nil
		}
		entries, err := opened.ReadDir(-1)
		closeErr := opened.Close()
		if err != nil {
			return err
		}
		if closeErr != nil {
			return closeErr
		}
		for _, entry := range entries {
			if err := ctx.Err(); err != nil {
				return err
			}
			name := entry.Name()
			if strings.HasPrefix(name, ".") {
				continue
			}
			childAbs := filepath.Join(dirAbs, name)
			childRel := name
			if relDir != "." {
				childRel = filepath.ToSlash(filepath.Join(filepath.FromSlash(relDir), name))
			}
			if entry.Type()&fs.ModeSymlink != 0 {
				addScanWarning(&result, fmt.Sprintf("Skipped symbolic link: %s", childRel))
				continue
			}
			info, err := os.Lstat(childAbs)
			if err != nil {
				return err
			}
			if info.Mode()&os.ModeSymlink != 0 {
				addScanWarning(&result, fmt.Sprintf("Skipped symbolic link: %s", childRel))
				continue
			}
			if matcher != nil && matcher.Match(root, childAbs, info.IsDir()) {
				continue
			}
			if unsupportedPath(name, info.IsDir()) {
				addScanWarning(&result, fmt.Sprintf("Skipped unsupported package or cloud placeholder: %s", childRel))
				continue
			}
			if reason := platformUnsupported(childAbs, info); reason != "" {
				addScanWarning(&result, fmt.Sprintf("Skipped %s: %s", reason, childRel))
				continue
			}
			if info.IsDir() {
				childDepth := depth + 1
				if childDepth > recurseLevel {
					continue
				}
				if err := walk(childAbs, childRel, info, childDepth); err != nil {
					return err
				}
				continue
			}
			if !regularFile(info) {
				addScanWarning(&result, fmt.Sprintf("Skipped unsupported file type: %s", childRel))
				continue
			}
			fileFP, err := plans.Snapshot(childAbs, false)
			if err != nil {
				if plans.IsCode(err, "unsupported_symlink") {
					addScanWarning(&result, fmt.Sprintf("Skipped symbolic link: %s", childRel))
					continue
				}
				return err
			}
			if fileFP.Device != rootFP.Device {
				addScanWarning(&result, fmt.Sprintf("Skipped nested volume file: %s", childRel))
				continue
			}
			result.files = append(result.files, fileRecord{rel: childRel, abs: childAbs, info: info, fp: fileFP})
			if len(result.files)%250 == 0 {
				sendProgress(sink, plans.Progress{Stage: "discovery", FilesSeen: len(result.files), Message: "Scanning eligible files"})
			}
		}
		return nil
	}
	if err := walk(root, ".", rootInfo, 0); err != nil {
		return result, err
	}
	if result.omittedWarnings > 0 {
		result.warnings = append(result.warnings, fmt.Sprintf("%d additional unsupported or changed items were skipped", result.omittedWarnings))
	}
	sort.Slice(result.files, func(i, j int) bool { return result.files[i].rel < result.files[j].rel })
	result.warnings = cleanWarnings(result.warnings)
	sendProgress(sink, plans.Progress{Stage: "discovery", Completed: len(result.files), Total: len(result.files), FilesSeen: len(result.files), Message: "Discovery complete"})
	return result, nil
}

func (s *Service) ignoreMatcher(root string, patterns []string) (*ignore.IgnoreMatcher, error) {
	return ignore.LoadIgnoreMatcher(root, patterns)
}

func addScanWarning(result *scanResult, warning string) {
	const warningCap = 100
	if len(result.warnings) < warningCap {
		result.warnings = append(result.warnings, warning)
		return
	}
	result.omittedWarnings++
}

func rootFingerprint(root string) (plans.Fingerprint, error) { return plans.Snapshot(root, false) }

func withinRoot(root, relative string) (string, error) {
	if err := plans.ValidateRelative(relative); err != nil {
		return "", err
	}
	joined := filepath.Join(root, filepath.FromSlash(relative))
	abs, err := filepath.Abs(joined)
	if err != nil {
		return "", err
	}
	rel, err := filepath.Rel(root, abs)
	if err != nil || rel == ".." || strings.HasPrefix(rel, ".."+string(filepath.Separator)) || filepath.IsAbs(rel) {
		return "", &plans.Error{Code: "invalid_path", Message: fmt.Sprintf("path %q escapes the selected root", relative)}
	}
	return abs, nil
}

func isNotExist(err error) bool { return errors.Is(err, os.ErrNotExist) }

var _ = errors.Is
