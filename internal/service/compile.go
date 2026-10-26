package service

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"

	"github.com/electr1fy0/sorta/internal/plans"
	"golang.org/x/text/cases"
	"golang.org/x/text/unicode/norm"
)

func (s *Service) compilePlan(ctx context.Context, plan plans.Plan, candidates []candidate, explicitDirs []directoryCandidate) (plans.Plan, error) {
	for i := range candidates {
		if err := ctx.Err(); err != nil {
			return plans.Plan{}, err
		}
		if err := plans.ValidateRelative(candidates[i].file.rel); err != nil {
			return plans.Plan{}, err
		}
		candidates[i].destination = filepath.ToSlash(filepath.Clean(filepath.FromSlash(candidates[i].destination)))
		if err := plans.ValidateRelative(candidates[i].destination); err != nil {
			return plans.Plan{}, err
		}
		if reservedServicePath(candidates[i].destination) && !(candidates[i].kind == "dedupe" && strings.HasPrefix(candidates[i].destination, ".sorta/holding/")) {
			return plans.Plan{}, &plans.Error{Code: "reserved_path", Message: fmt.Sprintf("destination %q is reserved for Sorta transaction data", candidates[i].destination)}
		}
		if candidates[i].file.fp.Inode == 0 || candidates[i].file.fp.Device == 0 {
			// Device zero is valid on some filesystems; the operation still has
			// size/time identity. Inode zero, however, is not a useful local identity.
			if candidates[i].file.fp.Inode == 0 {
				candidates[i].file.fp, _ = plans.Snapshot(candidates[i].file.abs, false)
			}
		}
	}
	if err := validateDestinations(plan.Root, candidates); err != nil {
		return plans.Plan{}, err
	}

	dirs := make(map[string]directoryCandidate)
	for _, item := range explicitDirs {
		if err := plans.ValidateRelative(item.rel); err != nil {
			return plans.Plan{}, err
		}
		if reservedServicePath(item.rel) {
			return plans.Plan{}, &plans.Error{Code: "reserved_path", Message: fmt.Sprintf("directory %q is reserved for Sorta transaction data", item.rel)}
		}
		dirs[item.rel] = item
	}
	for _, item := range candidates {
		parent := filepath.ToSlash(filepath.Dir(filepath.FromSlash(item.destination)))
		if parent == "." {
			continue
		}
		for _, ancestor := range parentPaths(parent) {
			if _, ok := dirs[ancestor]; !ok {
				dirs[ancestor] = directoryCandidate{rel: ancestor, reason: "Created for planned file placement"}
			}
		}
	}

	rootFP := plan.RootFingerprint
	if rootFP.Device == 0 && rootFP.Inode == 0 {
		var err error
		rootFP, err = plans.Snapshot(plan.Root, false)
		if err != nil {
			return plans.Plan{}, err
		}
		plan.RootFingerprint = rootFP
	}
	createdDirs, err := s.filterDirectories(plan.Root, rootFP.Device, dirs)
	if err != nil {
		return plans.Plan{}, err
	}
	allOps := make([]plans.Operation, 0, len(createdDirs)+len(candidates))
	dirIDs := make(map[string]string, len(createdDirs))
	for _, dir := range createdDirs {
		dirIDs[dir.rel] = stableOperationID(plan.ID, plans.KindMkdir, "", dir.rel)
	}
	for _, dir := range createdDirs {
		id := dirIDs[dir.rel]
		depends := []string{}
		parent := filepath.ToSlash(filepath.Dir(filepath.FromSlash(dir.rel)))
		for parent != "." {
			if parentID := dirIDs[parent]; parentID != "" {
				depends = append(depends, parentID)
				break
			}
			parent = filepath.ToSlash(filepath.Dir(filepath.FromSlash(parent)))
		}
		allOps = append(allOps, plans.Operation{ID: id, Kind: plans.KindMkdir, Destination: dir.rel, Reason: dir.reason, DependsOn: depends})
	}

	// Group operations whose destinations are currently occupied by another
	// planned source. The transaction engine stages these moves together and the
	// selection validator keeps the set intact.
	assignCollisionGroups(plan.ID, candidates)
	for _, item := range candidates {
		if err := ctx.Err(); err != nil {
			return plans.Plan{}, err
		}
		id := stableOperationID(plan.ID, item.kind, item.file.rel, item.destination)
		depends := []string{}
		parent := filepath.ToSlash(filepath.Dir(filepath.FromSlash(item.destination)))
		if parent == "." {
			parent = ""
		}
		for parent != "" {
			if parentID := dirIDs[parent]; parentID != "" {
				depends = append(depends, parentID)
				break
			}
			parent = filepath.ToSlash(filepath.Dir(filepath.FromSlash(parent)))
			if parent == "." {
				parent = ""
			}
		}
		allOps = append(allOps, plans.Operation{
			ID:          id,
			Kind:        item.kind,
			Source:      item.file.rel,
			Destination: item.destination,
			Size:        item.file.info.Size(),
			Fingerprint: item.file.fp,
			Reason:      item.reason,
			GroupID:     item.groupID,
			DependsOn:   depends,
		})
	}
	sort.SliceStable(allOps, func(i, j int) bool {
		a, b := allOps[i], allOps[j]
		if a.Kind == plans.KindMkdir && b.Kind != plans.KindMkdir {
			return true
		}
		if b.Kind == plans.KindMkdir && a.Kind != plans.KindMkdir {
			return false
		}
		if a.Kind == plans.KindMkdir && b.Kind == plans.KindMkdir {
			depthA, depthB := pathDepth(a.Destination), pathDepth(b.Destination)
			if depthA != depthB {
				return depthA < depthB
			}
			return a.Destination < b.Destination
		}
		if a.Source != b.Source {
			return a.Source < b.Source
		}
		return a.Destination < b.Destination
	})
	plan.Operations = allOps
	return plan, nil
}

func reservedServicePath(path string) bool {
	first, _, _ := strings.Cut(path, "/")
	// APFS and HFS+ are commonly case-insensitive, so case variants still
	// address the transaction store on a default macOS volume.
	return strings.EqualFold(first, ".sorta")
}

func (s *Service) filterDirectories(root string, rootDevice uint64, directories map[string]directoryCandidate) ([]directoryCandidate, error) {
	keys := make([]string, 0, len(directories))
	for rel := range directories {
		keys = append(keys, rel)
	}
	sort.Slice(keys, func(i, j int) bool {
		depthI, depthJ := pathDepth(keys[i]), pathDepth(keys[j])
		if depthI != depthJ {
			return depthI < depthJ
		}
		return keys[i] < keys[j]
	})
	out := make([]directoryCandidate, 0, len(keys))
	knownMissingParent := make(map[string]bool)
	for _, rel := range keys {
		// The transaction store owns `.sorta` and creates it as durable
		// journal infrastructure before applying any reviewed operations.
		if rel == ".sorta" {
			path, err := withinRoot(root, rel)
			if err != nil {
				return nil, err
			}
			if _, err := os.Lstat(path); isNotExist(err) {
				knownMissingParent[rel] = true
				continue
			}
		}
		path, err := withinRoot(root, rel)
		if err != nil {
			return nil, err
		}
		parent := filepath.ToSlash(filepath.Dir(filepath.FromSlash(rel)))
		if parent != "." && knownMissingParent[parent] {
			knownMissingParent[rel] = true
			out = append(out, directories[rel])
			continue
		}
		info, err := os.Lstat(path)
		if err != nil {
			if !isNotExist(err) {
				return nil, err
			}
			knownMissingParent[rel] = true
			out = append(out, directories[rel])
			continue
		}
		if info.Mode()&os.ModeSymlink != 0 || !info.IsDir() {
			return nil, &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("planned directory %q is occupied by a non-directory or symbolic link", rel)}
		}
		fp, err := plans.Snapshot(path, false)
		if err != nil {
			return nil, err
		}
		if fp.Device != rootDevice {
			return nil, &plans.Error{Code: "unsupported_volume", Message: fmt.Sprintf("planned directory %q is on a different volume", rel)}
		}
	}
	return out, nil
}

func validateDestinations(root string, candidates []candidate) error {
	destinations := make(map[string]string, len(candidates))
	sources := make(map[string]int, len(candidates))
	for i, item := range candidates {
		key := collisionKey(item.file.rel)
		if prev, ok := sources[key]; ok && candidates[prev].file.rel != item.file.rel {
			return &plans.Error{Code: "duplicate_source", Message: fmt.Sprintf("more than one operation targets source %q", item.file.rel)}
		}
		sources[key] = i
	}
	for _, item := range candidates {
		key := collisionKey(item.destination)
		if previous, ok := destinations[key]; ok && previous != item.file.rel {
			return &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("multiple files would be placed at %q", item.destination)}
		}
		destinations[key] = item.file.rel
		destPath, err := withinRoot(root, item.destination)
		if err != nil {
			return err
		}
		if err := checkNoSymlinkParents(root, filepath.Dir(destPath)); err != nil {
			return err
		}
		info, err := os.Lstat(destPath)
		if err == nil {
			if filepath.Clean(destPath) == filepath.Clean(filepath.Join(root, filepath.FromSlash(item.file.rel))) {
				continue
			}
			if sourceIndex, planned := sources[key]; planned && candidates[sourceIndex].file.rel != item.file.rel {
				continue
			}
			sourcePath := filepath.Join(root, filepath.FromSlash(item.file.rel))
			if sourceInfo, sourceErr := os.Lstat(sourcePath); sourceErr == nil && os.SameFile(info, sourceInfo) {
				continue
			}
			return &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("destination %q already exists", item.destination)}
		}
		if !isNotExist(err) {
			return err
		}
	}
	return nil
}

func checkNoSymlinkParents(root, parent string) error {
	rel, err := filepath.Rel(root, parent)
	if err != nil {
		return err
	}
	if rel == "." {
		return nil
	}
	if rel == ".." || strings.HasPrefix(rel, ".."+string(filepath.Separator)) {
		return &plans.Error{Code: "invalid_path", Message: "destination parent escapes selected root"}
	}
	current := root
	for _, part := range strings.Split(rel, string(filepath.Separator)) {
		if part == "." || part == "" {
			continue
		}
		current = filepath.Join(current, part)
		info, err := os.Lstat(current)
		if err != nil {
			if isNotExist(err) {
				return nil
			}
			return err
		}
		if info.Mode()&os.ModeSymlink != 0 {
			return &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("destination parent %q contains a symbolic link", filepath.ToSlash(current))}
		}
		if !info.IsDir() {
			return &plans.Error{Code: "destination_conflict", Message: fmt.Sprintf("destination parent %q is not a directory", filepath.ToSlash(current))}
		}
	}
	return nil
}

func assignCollisionGroups(planID string, candidates []candidate) {
	if len(candidates) < 2 {
		return
	}
	parents := make([]int, len(candidates))
	for i := range parents {
		parents[i] = i
	}
	var find func(int) int
	find = func(v int) int {
		if parents[v] != v {
			parents[v] = find(parents[v])
		}
		return parents[v]
	}
	union := func(a, b int) {
		ra, rb := find(a), find(b)
		if ra != rb {
			parents[rb] = ra
		}
	}
	sources := make(map[string]int, len(candidates))
	for i, item := range candidates {
		sources[collisionKey(item.file.rel)] = i
	}
	for i, item := range candidates {
		if sourceIndex, ok := sources[collisionKey(item.destination)]; ok && sourceIndex != i {
			union(i, sourceIndex)
		}
	}
	components := make(map[int][]int)
	for i := range candidates {
		root := find(i)
		components[root] = append(components[root], i)
	}
	for _, members := range components {
		if len(members) < 2 {
			continue
		}
		paths := make([]string, len(members))
		for i, index := range members {
			paths[i] = candidates[index].file.rel
		}
		sort.Strings(paths)
		sum := sha256.Sum256([]byte(planID + "\x00" + strings.Join(paths, "\x00")))
		group := "c_" + hex.EncodeToString(sum[:8])
		for _, index := range members {
			candidates[index].groupID = group
		}
	}
}

func stableOperationID(planID, kind, source, destination string) string {
	sum := sha256.Sum256([]byte(strings.Join([]string{planID, kind, source, destination}, "\x00")))
	return "op_" + hex.EncodeToString(sum[:12])
}

func collisionKey(path string) string {
	clean := filepath.ToSlash(filepath.Clean(filepath.FromSlash(path)))
	return norm.NFD.String(cases.Fold().String(clean))
}

func parentPaths(path string) []string {
	var out []string
	current := path
	for current != "." && current != "" {
		out = append(out, current)
		current = filepath.ToSlash(filepath.Dir(filepath.FromSlash(current)))
	}
	for i, j := 0, len(out)-1; i < j; i, j = i+1, j-1 {
		out[i], out[j] = out[j], out[i]
	}
	return out
}

func pathDepth(path string) int {
	if path == "" || path == "." {
		return 0
	}
	return strings.Count(path, "/") + 1
}
