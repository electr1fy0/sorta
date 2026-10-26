package service

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/electr1fy0/sorta/internal/hash"
	"github.com/electr1fy0/sorta/internal/plans"
)

func countServiceFullHashes(s *Service) *int {
	count := new(int)
	underlying := s.hashContent
	s.hashContent = func(ctx context.Context, path string) (plans.Fingerprint, error) {
		(*count)++
		return underlying(ctx, path)
	}
	return count
}

func TestDuplicateScanUsesEightKiBProbeToRejectDistinctHeaders(t *testing.T) {
	root := makeRoot(t)
	writeFile(t, root, "a.bin", strings.Repeat("a", 24*1024))
	writeFile(t, root, "b.bin", strings.Repeat("b", 24*1024))
	s := testService(t, Options{CacheDir: filepath.Join(t.TempDir(), "cache")})
	fullReads := countServiceFullHashes(s)

	plan, err := s.Plan(context.Background(), Request{Root: root, Mode: "duplicates"}, nil)
	if err != nil {
		t.Fatalf("Plan() error = %v", err)
	}
	if *fullReads != 0 {
		t.Fatalf("full-file hashing calls = %d, want 0 for distinct 8 KiB headers", *fullReads)
	}
	if len(plan.DuplicateGroups) != 0 || len(plan.Operations) != 0 {
		t.Fatalf("different files unexpectedly grouped as duplicates: groups=%+v operations=%+v", plan.DuplicateGroups, plan.Operations)
	}
}

func TestDuplicateScanPersistsAndReusesExplicitCache(t *testing.T) {
	root := makeRoot(t)
	contents := strings.Repeat("same bytes with a common 8 KiB header", 512)
	writeFile(t, root, "a.bin", contents)
	writeFile(t, root, "b.bin", contents)
	cacheDir := filepath.Join(t.TempDir(), "explicit-cache")
	dataDir := t.TempDir()

	first := New(Options{DataDir: dataDir, CacheDir: cacheDir})
	firstReads := countServiceFullHashes(first)
	firstPlan, err := first.Plan(context.Background(), Request{Root: root, Mode: "duplicates"}, nil)
	if err != nil {
		t.Fatalf("first Plan() error = %v", err)
	}
	if len(firstPlan.DuplicateGroups) != 1 || *firstReads != 2 {
		t.Fatalf("first scan: groups=%d full hashes=%d, want 1 and 2", len(firstPlan.DuplicateGroups), *firstReads)
	}
	cachePath := filepath.Join(cacheDir, "hash-cache.json")
	if _, err := os.Stat(cachePath); err != nil {
		t.Fatalf("cache was not saved under explicit CacheDir: %v", err)
	}

	second := New(Options{DataDir: dataDir, CacheDir: cacheDir})
	secondReads := countServiceFullHashes(second)
	secondPlan, err := second.Plan(context.Background(), Request{Root: root, Mode: "duplicates"}, nil)
	if err != nil {
		t.Fatalf("second Plan() error = %v", err)
	}
	if len(secondPlan.DuplicateGroups) != 1 || *secondReads != 0 {
		t.Fatalf("cached scan: groups=%d service full hashes=%d, want 1 and 0", len(secondPlan.DuplicateGroups), *secondReads)
	}
}

func TestMalformedDuplicateCacheFallsBackToFullHashes(t *testing.T) {
	root := makeRoot(t)
	contents := strings.Repeat("identical body", 1024)
	writeFile(t, root, "a.bin", contents)
	writeFile(t, root, "b.bin", contents)
	cacheDir := t.TempDir()
	cachePath := filepath.Join(cacheDir, "hash-cache.json")
	if err := os.WriteFile(cachePath, []byte("{ definitely not json"), 0600); err != nil {
		t.Fatal(err)
	}
	s := New(Options{DataDir: t.TempDir(), CacheDir: cacheDir})
	fullReads := countServiceFullHashes(s)

	plan, err := s.Plan(context.Background(), Request{Root: root, Mode: "duplicates"}, nil)
	if err != nil {
		t.Fatalf("Plan() error = %v", err)
	}
	if *fullReads != 2 || len(plan.DuplicateGroups) != 1 {
		t.Fatalf("fallback: full hashes=%d duplicate groups=%d, want 2 and 1", *fullReads, len(plan.DuplicateGroups))
	}
	data, err := os.ReadFile(cachePath)
	if err != nil {
		t.Fatal(err)
	}
	if !json.Valid(data) {
		t.Fatalf("fallback did not replace malformed cache with valid JSON: %q", data)
	}
}

func TestCachedDuplicatePlanCannotApplyAfterSameSizeContentChange(t *testing.T) {
	root := makeRoot(t)
	keeper := writeFile(t, root, "a.bin", strings.Repeat("x", 32*1024))
	changed := writeFile(t, root, "b.bin", strings.Repeat("x", 32*1024))
	cacheDir := filepath.Join(t.TempDir(), "cache")
	s := New(Options{DataDir: t.TempDir(), CacheDir: cacheDir})
	plan, err := s.Plan(context.Background(), Request{Root: root, Mode: "duplicates"}, nil)
	if err != nil {
		t.Fatalf("Plan() error = %v", err)
	}
	if len(plan.DuplicateGroups) != 1 {
		t.Fatalf("duplicate groups = %d, want 1", len(plan.DuplicateGroups))
	}
	before, err := os.Stat(changed)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(changed, []byte(strings.Repeat("y", 32*1024)), 0644); err != nil {
		t.Fatal(err)
	}
	if err := os.Chtimes(changed, before.ModTime(), before.ModTime()); err != nil {
		t.Fatal(err)
	}

	_, err = s.Apply(context.Background(), plan.ID, allIDs(plan), "tampered-cache-test", nil)
	if errorCode(err) != "stale_plan" {
		t.Fatalf("Apply() after same-size content change error = %v, want stale_plan", err)
	}
	for _, path := range []string{keeper, changed} {
		if _, statErr := os.Stat(path); statErr != nil {
			t.Errorf("Apply() moved or removed %q: %v", path, statErr)
		}
	}
	if errors.Is(err, os.ErrNotExist) {
		t.Fatal("unexpected missing source after rejected stale plan")
	}
}

func TestRestoredModificationTimeInvalidatesDuplicateHashCacheByChangeTime(t *testing.T) {
	root := makeRoot(t)
	prefix := strings.Repeat("p", duplicateProbeBytes)
	bodyA := strings.Repeat("a", 16*1024)
	bodyB := strings.Repeat("b", 16*1024)
	writeFile(t, root, "a.bin", prefix+bodyA)
	changed := writeFile(t, root, "b.bin", prefix+bodyA)
	cacheDir := filepath.Join(t.TempDir(), "cache")
	s := New(Options{DataDir: t.TempDir(), CacheDir: cacheDir})
	firstReads := countServiceFullHashes(s)
	first, err := s.Plan(context.Background(), Request{Root: root, Mode: "duplicates"}, nil)
	if err != nil {
		t.Fatalf("initial Plan() error = %v", err)
	}
	if len(first.DuplicateGroups) != 1 || *firstReads != 2 {
		t.Fatalf("initial scan groups=%d full hashes=%d, want 1 and 2", len(first.DuplicateGroups), *firstReads)
	}
	beforeFingerprint, err := hash.GetFingerprint(changed)
	if err != nil {
		t.Fatal(err)
	}
	beforeInfo, err := os.Stat(changed)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(changed, []byte(prefix+bodyB), 0644); err != nil {
		t.Fatal(err)
	}
	if err := os.Chtimes(changed, beforeInfo.ModTime(), beforeInfo.ModTime()); err != nil {
		t.Fatal(err)
	}
	afterFingerprint, err := hash.GetFingerprint(changed)
	if err != nil {
		t.Fatal(err)
	}
	if beforeFingerprint.ChangeTime == afterFingerprint.ChangeTime {
		t.Skip("filesystem does not expose a change-time that distinguishes the restored-mtime edit")
	}

	secondReads := countServiceFullHashes(s)
	second, err := s.Plan(context.Background(), Request{Root: root, Mode: "duplicates"}, nil)
	if err != nil {
		t.Fatalf("re-analysis after edit error = %v", err)
	}
	if len(second.DuplicateGroups) != 0 {
		t.Fatalf("restored-mtime content change remained a duplicate: %+v", second.DuplicateGroups)
	}
	if *secondReads != 1 {
		t.Fatalf("full hashes after cache invalidation = %d, want 1 changed candidate", *secondReads)
	}
}
