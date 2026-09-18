package hash

import (
	"os"
	"path/filepath"
	"testing"
)

func TestHashCacheGetPut(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)

	cache, err := LoadHashCache()
	if err != nil {
		t.Fatal(err)
	}

	fp := FileFingerprint{Size: 100, ModTime: 12345, Inode: 99}

	// Should miss on empty cache
	_, ok := cache.Get("/some/path", fp)
	if ok {
		t.Error("expected cache miss on empty cache")
	}

	// Put and get
	cache.Put("/some/path", fp, "abc123")
	got, ok := cache.Get("/some/path", fp)
	if !ok {
		t.Fatal("expected cache hit after put")
	}
	if got != "abc123" {
		t.Errorf("got hash %q, want %q", got, "abc123")
	}
}

func TestHashCacheStaleFingerprint(t *testing.T) {
	cache := &HashCache{
		path:    filepath.Join(t.TempDir(), "cache.json"),
		entries: make(map[string]hashCacheEntry),
	}

	oldFp := FileFingerprint{Size: 100, ModTime: 1, Inode: 1}
	newFp := FileFingerprint{Size: 200, ModTime: 2, Inode: 2}

	cache.Put("/path", oldFp, "hash1")
	_, ok := cache.Get("/path", newFp)
	if ok {
		t.Error("expected cache miss when fingerprint changed")
	}
}

func TestHashCacheSave(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)

	cache, err := LoadHashCache()
	if err != nil {
		t.Fatal(err)
	}

	// No save needed when not dirty
	if err := cache.Save(); err != nil {
		t.Fatal(err)
	}

	cache.Put("/path", FileFingerprint{Size: 1, ModTime: 1, Inode: 1}, "hash1")

	if !cache.dirty {
		t.Error("expected cache to be dirty after put")
	}

	if err := cache.Save(); err != nil {
		t.Fatal(err)
	}

	if cache.dirty {
		t.Error("expected cache to be clean after save")
	}

	// Reload and verify
	cache2, err := LoadHashCache()
	if err != nil {
		t.Fatal(err)
	}
	got, ok := cache2.Get("/path", FileFingerprint{Size: 1, ModTime: 1, Inode: 1})
	if !ok || got != "hash1" {
		t.Errorf("after reload got (%q, %v), want (%q, true)", got, ok, "hash1")
	}
}

func TestLoadHashCacheNonExistent(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)

	cache, err := LoadHashCache()
	if err != nil {
		t.Fatal(err)
	}
	if cache == nil {
		t.Fatal("expected non-nil cache")
	}
}

func TestLoadHashCacheCorrupt(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)

	sortaDir := filepath.Join(home, ".sorta")
	os.MkdirAll(sortaDir, 0755)
	os.WriteFile(filepath.Join(sortaDir, "hash-cache.json"), []byte("not json"), 0644)

	cache, err := LoadHashCache()
	if err != nil {
		t.Fatal(err)
	}
	if cache == nil {
		t.Fatal("expected non-nil cache even with corrupt data")
	}
}

type dummyFileInfo struct {
	os.FileInfo
}

func (d dummyFileInfo) Sys() any {
	return nil
}

func TestGetFingerprint_And_Inode(t *testing.T) {
	dir := t.TempDir()
	f := filepath.Join(dir, "test.txt")
	_ = os.WriteFile(f, []byte("content"), 0644)

	// Existing file
	fp, err := GetFingerprint(f)
	if err != nil {
		t.Fatalf("GetFingerprint failed: %v", err)
	}
	if fp.Size != 7 {
		t.Errorf("fp.Size = %d, want 7", fp.Size)
	}

	// Non-existent file
	_, err = GetFingerprint("/dev/null/impossible/file")
	if err == nil {
		t.Error("expected error for non-existent file in GetFingerprint")
	}

	// Inode with non-Stat_t Sys()
	ino := inodeFromFileInfo(dummyFileInfo{})
	if ino != 0 {
		t.Errorf("expected 0 for dummyFileInfo inode, got %d", ino)
	}
}

func TestHashCache_PutDuplicate_And_SaveNotDirty(t *testing.T) {
	cache := &HashCache{
		path:    filepath.Join(t.TempDir(), "cache.json"),
		entries: make(map[string]hashCacheEntry),
	}

	fp := FileFingerprint{Size: 10, ModTime: 10, Inode: 10}
	cache.Put("p1", fp, "hash1")

	// Save dirty
	if err := cache.Save(); err != nil {
		t.Fatalf("Save failed: %v", err)
	}

	// Save when not dirty -> returns nil early
	if err := cache.Save(); err != nil {
		t.Fatalf("Save not dirty failed: %v", err)
	}

	// Put identical entry -> dirty stays false
	cache.Put("p1", fp, "hash1")
	if cache.dirty {
		t.Error("expected dirty to remain false on duplicate Put")
	}
}

func TestLoadHashCache_EmptyFile(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("SORTA_DIR", dir)

	emptyCache := filepath.Join(dir, "hash-cache.json")
	_ = os.WriteFile(emptyCache, []byte(""), 0644)

	cache, err := LoadHashCache()
	if err != nil || cache == nil {
		t.Fatalf("LoadHashCache empty file failed: %v", err)
	}
}
