package service

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"github.com/electr1fy0/sorta/internal/config"
	"github.com/electr1fy0/sorta/internal/hash"
	"github.com/electr1fy0/sorta/internal/plans"
	"github.com/electr1fy0/sorta/internal/rename"
)

type candidate struct {
	file        fileRecord
	destination string
	kind        string
	reason      string
	groupID     string
}

type directoryCandidate struct {
	rel    string
	reason string
}

type virtualFile struct {
	file    fileRecord
	current string
	reasons []string
	removed bool
	groupID string
	finalOp string
}

func (s *Service) plan(ctx context.Context, request Request, sink ProgressSink) (plans.Plan, error) {
	if err := ctx.Err(); err != nil {
		return plans.Plan{}, err
	}
	request = cloneRequest(request)
	if request.ContinuationID != "" {
		return s.continueGoal(ctx, request, sink)
	}
	mode, err := normalizeMode(request.Mode)
	if err != nil {
		return plans.Plan{}, err
	}
	if request.RecurseLevel < 0 {
		return plans.Plan{}, &plans.Error{Code: "invalid_recurse_level", Message: "recurse_level cannot be negative"}
	}
	root, err := canonicalRoot(request.Root)
	if err != nil {
		return plans.Plan{}, err
	}
	request.Root = root
	if unsupportedPath(filepath.Base(root), true) {
		return plans.Plan{}, &plans.Error{Code: "unsupported_package", Message: "selected root is a package or cloud placeholder"}
	}
	rootFP, err := rootFingerprint(root)
	if err != nil {
		return plans.Plan{}, err
	}
	planID, err := newID()
	if err != nil {
		return plans.Plan{}, err
	}
	basePlan := plans.Plan{ID: planID, Root: root, Mode: mode, RootFingerprint: rootFP, CreatedAt: time.Now().UTC(), Operations: []plans.Operation{}}
	if mode == "goal" {
		return s.planGoal(ctx, request, sink, basePlan)
	}

	configDoc, configData, err := s.configForRequest(ctx, root, request)
	if err != nil {
		return plans.Plan{}, err
	}
	basePlan.Warnings = append(basePlan.Warnings, configDoc.Warnings...)
	patterns := append([]string(nil), request.Ignore...)
	patterns = append(patterns, configData.Blacklist...)
	matcher, err := s.ignoreMatcher(root, patterns)
	if err != nil {
		return plans.Plan{}, fmt.Errorf("load ignore rules: %w", err)
	}
	scan, err := s.scan(ctx, root, effectiveRecurseLevel(request), matcher, sink)
	if err != nil {
		return plans.Plan{}, err
	}
	basePlan.Warnings = append(basePlan.Warnings, scan.warnings...)
	var candidates []candidate
	var directories []directoryCandidate
	var groups []plans.DuplicateGroup
	var duplicateWarnings []string
	switch mode {
	case "rules":
		if request.arrivals != nil {
			filtered := scan.files[:0]
			for _, f := range scan.files {
				if fp, ok := request.arrivals[f.rel]; ok && fp == f.fp {
					filtered = append(filtered, f)
				}
			}
			scan.files = filtered
		}
		candidates, err = ruleCandidates(scan.files, configData)
	case "rename", "ai_rename":
		if mode == "ai_rename" || len(request.Hints) > 0 {
			basePlan.Warnings = append(basePlan.Warnings, "AI rename sends filenames and hints to the model provider; file contents are not sent")
		}
		candidates, err = s.renameCandidates(ctx, request, scan.files, sink, mode == "ai_rename")
	case "duplicates":
		candidates, groups, duplicateWarnings, err = s.duplicateCandidates(ctx, request, planID, scan.files, sink)
	default:
		err = &plans.Error{Code: "unsupported_mode", Message: fmt.Sprintf("unsupported planning mode %q", mode)}
	}
	if err != nil {
		return plans.Plan{}, err
	}
	basePlan.Warnings = append(basePlan.Warnings, duplicateWarnings...)
	basePlan.Warnings = append(basePlan.Warnings, s.operationWarnings(candidates, groups)...)
	compiled, err := s.compilePlan(ctx, basePlan, candidates, directories)
	if err != nil {
		return plans.Plan{}, err
	}
	compiled.DuplicateGroups = groups
	compiled.Summary = summaryFor(compiled)
	compiled.Warnings = cleanWarnings(compiled.Warnings)
	if err := s.validateCompiledPlan(ctx, compiled); err != nil {
		return plans.Plan{}, err
	}
	if err := s.revalidatePlanRoot(compiled); err != nil {
		return plans.Plan{}, err
	}
	s.putPlan(compiled)
	return clonePlan(compiled), nil
}

func effectiveRecurseLevel(request Request) int {
	if request.RecurseLevel == 0 && !request.RecurseLevelSet {
		return defaultRecurse
	}
	return request.RecurseLevel
}

func normalizeMode(mode string) (string, error) {
	switch strings.ToLower(strings.TrimSpace(mode)) {
	case "rules", "sort", "organization", "organize":
		return "rules", nil
	case "duplicate", "duplicates", "dedupe":
		return "duplicates", nil
	case "rename", "renaming":
		return "rename", nil
	case "ai_rename", "ai-rename":
		return "ai_rename", nil
	case "goal", "agent":
		return "goal", nil
	default:
		return "", &plans.Error{Code: "unsupported_mode", Message: fmt.Sprintf("unsupported planning mode %q", mode)}
	}
}

func (s *Service) configForRequest(ctx context.Context, root string, request Request) (ConfigDocument, *config.ConfigData, error) {
	if request.ConfigText != "" {
		_, warnings, err := validateConfigText(request.ConfigText)
		if err != nil {
			return ConfigDocument{}, nil, err
		}
		cfg, err := config.ParseText(request.ConfigText)
		if err != nil {
			return ConfigDocument{}, nil, err
		}
		return ConfigDocument{Path: request.ConfigPath, Text: request.ConfigText, Revision: revision([]byte(request.ConfigText)), Warnings: warnings}, cfg, nil
	}
	doc, cfg, err := s.loadConfig(ctx, root, request.ConfigPath)
	return doc, cfg, err
}

func ruleCandidates(files []fileRecord, cfg *config.ConfigData) ([]candidate, error) {
	if cfg == nil {
		return nil, &plans.Error{Code: "config_missing", Message: "no effective configuration is available"}
	}
	var out []candidate
	for _, file := range files {
		folder := config.Categorize(*cfg, filepath.Base(file.rel))
		if folder == "" {
			continue
		}
		folder = filepath.ToSlash(filepath.Clean(folder))
		if err := plans.ValidateRelative(folder); err != nil {
			return nil, &plans.Error{Code: "invalid_config_destination", Message: fmt.Sprintf("rule folder %q is not a safe relative path", folder)}
		}
		destination := filepath.ToSlash(filepath.Join(filepath.FromSlash(folder), filepath.Base(filepath.FromSlash(file.rel))))
		if destination == file.rel {
			continue
		}
		out = append(out, candidate{file: file, destination: destination, kind: plans.KindMove, reason: fmt.Sprintf("Matched sorting rule for %q", folder)})
	}
	return out, nil
}

func (s *Service) renameCandidates(ctx context.Context, request Request, files []fileRecord, sink ProgressSink, forceAI bool) ([]candidate, error) {
	if err := validateHints(request.Hints); err != nil {
		return nil, err
	}
	caseType, err := rename.ParseCaseType(request.Case)
	if err != nil {
		return nil, err
	}
	newNames := make([]string, len(files))
	for i, file := range files {
		newNames[i] = filepath.Base(filepath.FromSlash(file.rel))
	}
	if forceAI || len(request.Hints) > 0 {
		client, err := s.modelClient(request)
		if err != nil {
			return nil, err
		}
		sendProgress(sink, plans.Progress{Stage: "ai_rename", Message: "Sending filename basenames and rename hints to the model provider; file contents and full paths are not sent"})
		newNames, err = llmRename(ctx, client, request.Model, request.Hints, newNames)
		if err != nil {
			return nil, err
		}
	}
	var out []candidate
	reason := renameReason(request)
	if forceAI {
		reason = "Renamed using the model and filename only"
	}
	for i, file := range files {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		oldName := filepath.Base(filepath.FromSlash(file.rel))
		newName := newNames[i]
		if caseType != rename.CaseNone {
			newName = caseType.Apply(newName)
		}
		if err := validateGeneratedName(oldName, newName); err != nil {
			return nil, &plans.Error{Code: "invalid_model_output", Message: fmt.Sprintf("rename suggestion for %q is unsafe: %v", file.rel, err)}
		}
		if newName == oldName {
			continue
		}
		destination := filepath.ToSlash(filepath.Join(filepath.Dir(filepath.FromSlash(file.rel)), newName))
		if destination == "./" || destination == "." {
			destination = newName
		}
		out = append(out, candidate{file: file, destination: destination, kind: "rename", reason: reason})
	}
	sendProgress(sink, plans.Progress{Stage: "planning", Completed: len(out), Total: len(files), FilesSeen: len(files), Message: "Rename preview ready"})
	return out, nil
}

func renameReason(request Request) string {
	if len(request.Hints) > 0 {
		return "Renamed using your instructions and filename only"
	}
	caseType, _ := rename.ParseCaseType(request.Case)
	return "Applied " + caseType.String() + " filename casing"
}

func (s *Service) duplicateCandidates(ctx context.Context, request Request, planID string, files []fileRecord, sink ProgressSink) ([]candidate, []plans.DuplicateGroup, []string, error) {
	bySize := make(map[int64][]fileRecord)
	for _, file := range files {
		bySize[file.info.Size()] = append(bySize[file.info.Size()], file)
	}
	sizeKeys := make([]int64, 0, len(bySize))
	for size := range bySize {
		sizeKeys = append(sizeKeys, size)
	}
	sort.Slice(sizeKeys, func(i, j int) bool { return sizeKeys[i] < sizeKeys[j] })
	cache, cacheErr := s.duplicateHashCache()
	var warnings []string
	if cacheErr != nil {
		warnings = append(warnings, "The duplicate hash cache could not be loaded; this analysis will hash candidate contents directly")
	}
	byHash := make(map[string][]fileRecord)
	fullHashTotal := 0
	var partialGroups [][]fileRecord
	for _, size := range sizeKeys {
		group := bySize[size]
		if len(group) < 2 {
			continue
		}
		sort.Slice(group, func(i, j int) bool { return group[i].rel < group[j].rel })
		byPartial := make(map[string][]fileRecord)
		for _, file := range group {
			if err := ctx.Err(); err != nil {
				return nil, nil, warnings, err
			}
			partial, err := probeDuplicateHeader(ctx, file)
			if err != nil {
				return nil, nil, warnings, err
			}
			byPartial[partial] = append(byPartial[partial], file)
		}
		for _, candidates := range byPartial {
			if len(candidates) > 1 {
				partialGroups = append(partialGroups, candidates)
				fullHashTotal += len(candidates)
			}
		}
	}
	sort.Slice(partialGroups, func(i, j int) bool { return partialGroups[i][0].rel < partialGroups[j][0].rel })
	completed := 0
	for _, candidates := range partialGroups {
		for _, file := range candidates {
			if err := ctx.Err(); err != nil {
				return nil, nil, warnings, err
			}
			cacheFP, err := hash.GetFingerprintNoFollow(file.abs)
			if err != nil {
				return nil, nil, warnings, err
			}
			if !cacheFingerprintMatches(cacheFP, file.fp) {
				return nil, nil, warnings, changedFileError(file.rel)
			}
			contentHash, cacheHit := "", false
			if cache != nil {
				contentHash, cacheHit = cache.GetSHA256(file.abs, cacheFP)
			}
			if !cacheHit {
				fingerprint, hashErr := s.hashContent(ctx, file.abs)
				if hashErr != nil {
					return nil, nil, warnings, hashErr
				}
				if fingerprint.Size != file.fp.Size || fingerprint.Device != file.fp.Device || fingerprint.Inode != file.fp.Inode || fingerprint.ModTime != file.fp.ModTime || fingerprint.SHA256 == "" {
					return nil, nil, warnings, changedFileError(file.rel)
				}
				contentHash = fingerprint.SHA256
			}
			afterCacheFP, statErr := hash.GetFingerprintNoFollow(file.abs)
			if statErr != nil {
				return nil, nil, warnings, statErr
			}
			if afterCacheFP != cacheFP {
				return nil, nil, warnings, changedFileError(file.rel)
			}
			if !cacheHit && cache != nil {
				cache.Put(file.abs, cacheFP, contentHash)
			}
			file.fp.SHA256 = contentHash
			byHash[contentHash] = append(byHash[contentHash], file)
			completed++
			if completed%25 == 0 || completed == fullHashTotal {
				message := "Compared candidate contents with SHA-256"
				if cacheHit {
					message = "Reused cached candidate hashes; transaction validation will recheck file contents"
				}
				sendProgress(sink, plans.Progress{Stage: "hashing", Completed: completed, Total: fullHashTotal, FilesSeen: len(files), Message: message})
			}
		}
	}
	if cache != nil {
		if err := cache.Save(); err != nil {
			warnings = append(warnings, "The duplicate hash cache could not be saved; this does not affect the reviewed plan")
		}
	}
	hashes := make([]string, 0, len(byHash))
	for hash, group := range byHash {
		if len(group) > 1 {
			hashes = append(hashes, hash)
		}
	}
	sort.Strings(hashes)
	if len(request.Keepers) > 0 {
		validIDs := make(map[string]struct{}, len(hashes))
		for _, hash := range hashes {
			validIDs[groupID(hash)] = struct{}{}
		}
		for id := range request.Keepers {
			if _, ok := validIDs[id]; !ok {
				return nil, nil, warnings, &plans.Error{Code: "invalid_keeper", Message: fmt.Sprintf("keeper group %q is not present in this duplicate plan", id)}
			}
		}
	}
	var out []candidate
	var duplicateGroups []plans.DuplicateGroup
	for _, hash := range hashes {
		group := byHash[hash]
		sort.Slice(group, func(i, j int) bool { return group[i].rel < group[j].rel })
		id := groupID(hash)
		members := make([]string, len(group))
		fingerprints := make(map[string]plans.Fingerprint, len(group))
		for i := range group {
			members[i] = group[i].rel
			fingerprints[group[i].rel] = group[i].fp
		}
		keeper := members[0]
		if requested, ok := request.Keepers[id]; ok {
			if !containsString(members, requested) {
				return nil, nil, warnings, &plans.Error{Code: "invalid_keeper", Message: fmt.Sprintf("keeper %q is not a member of duplicate group %s", requested, id)}
			}
			keeper = requested
		}
		dupGroup := plans.DuplicateGroup{ID: id, Keeper: keeper, Members: members, Size: group[0].info.Size(), Fingerprints: fingerprints}
		duplicateGroups = append(duplicateGroups, dupGroup)
		for _, file := range group {
			if file.rel == keeper {
				continue
			}
			name := filepath.Base(filepath.FromSlash(file.rel))
			ext := filepath.Ext(name)
			stem := strings.TrimSuffix(name, ext)
			pathSum := sha256.Sum256([]byte(file.rel))
			destination := filepath.ToSlash(filepath.Join(".sorta", "holding", planID, id, stem+"_"+hex.EncodeToString(pathSum[:4])+ext))
			out = append(out, candidate{file: file, destination: destination, kind: "dedupe", reason: "Moved identical content to reversible holding", groupID: id})
		}
		inodeSet := make(map[[2]uint64]struct{})
		for _, file := range group {
			key := [2]uint64{file.fp.Device, file.fp.Inode}
			if file.fp.Inode == 0 {
				continue
			}
			if _, ok := inodeSet[key]; ok {
				warnings = append(warnings, fmt.Sprintf("Duplicate group %s contains hard-linked files; moving one link may not free disk space", id))
				break
			}
			inodeSet[key] = struct{}{}
		}
	}
	if len(request.Keepers) == 0 && len(duplicateGroups) > 0 {
		warnings = append(warnings, "Duplicate keeper defaults to the lexicographically first relative path in each group")
	}
	return out, duplicateGroups, warnings, nil
}

func cacheFingerprintMatches(cached hash.FileFingerprint, current plans.Fingerprint) bool {
	return cached.Size == current.Size && cached.ModTime == current.ModTime && cached.Inode == current.Inode && cached.Device == current.Device
}

func groupID(hash string) string {
	if len(hash) > 16 {
		hash = hash[:16]
	}
	return "g_" + hash
}

func containsString(items []string, value string) bool {
	for _, item := range items {
		if item == value {
			return true
		}
	}
	return false
}

func (s *Service) operationWarnings(candidates []candidate, groups []plans.DuplicateGroup) []string {
	var warnings []string
	for _, op := range candidates {
		if op.kind == "dedupe" {
			warnings = append(warnings, "Duplicate files will be moved to reversible holding; this does not guarantee freed disk space")
			break
		}
	}
	if len(groups) > 0 {
		warnings = append(warnings, "Duplicate contents were compared with full SHA-256 reads; changed files invalidate this plan")
	}
	return warnings
}

func summaryFor(plan plans.Plan) string {
	files := 0
	dirs := 0
	for _, operation := range plan.Operations {
		if operation.Kind == plans.KindMkdir {
			dirs++
		} else {
			files++
		}
	}
	return fmt.Sprintf("%d file operation(s), %d directory operation(s)", files, dirs)
}

func validateGeneratedName(original, candidate string) error {
	if candidate == "" || candidate == "." || candidate == ".." || strings.ContainsRune(candidate, '\x00') || strings.ContainsAny(candidate, `/\\`) {
		return fmt.Errorf("name must be a single safe filename")
	}
	if filepath.Base(candidate) != candidate {
		return fmt.Errorf("name contains path traversal")
	}
	if filepath.Ext(original) != filepath.Ext(candidate) {
		return fmt.Errorf("file extension must be preserved")
	}
	return nil
}

func (s *Service) revalidatePlanRoot(plan plans.Plan) error {
	current, err := plans.Snapshot(plan.Root, false)
	if err != nil {
		return err
	}
	if current.Device != plan.RootFingerprint.Device || current.Inode != plan.RootFingerprint.Inode {
		return &plans.Error{Code: "stale_plan", Message: "selected folder identity changed; analyze again", RecoveryAction: "analyze_again"}
	}
	return nil
}
