package hash

import (
	"encoding/json"
	"os"
	"path/filepath"
	"sync"

	"github.com/electr1fy0/sorta/internal/core"
)

const hashCacheFilename = "hash-cache.json"

type hashCacheEntry struct {
	Fingerprint FileFingerprint `json:"fingerprint"`
	Hash        string          `json:"hash"`
}

type HashCache struct {
	mu      sync.Mutex
	path    string
	entries map[string]hashCacheEntry
	dirty   bool
}

func LoadHashCache() (*HashCache, error) {
	sortaDir, err := core.GetSortaDir()
	if err != nil {
		return nil, err
	}
	if err := os.MkdirAll(sortaDir, 0755); err != nil {
		return nil, err
	}
	return LoadHashCacheAt(sortaDir)
}

// LoadHashCacheAt loads the duplicate-content cache from an explicit cache
// directory. It does not create the directory; Save creates it only when the
// cache has new entries. This lets callers keep cache data out of a selected
// organization root.
func LoadHashCacheAt(cacheDir string) (*HashCache, error) {
	if cacheDir == "" {
		return nil, os.ErrInvalid
	}
	cache := &HashCache{
		path:    filepath.Join(cacheDir, hashCacheFilename),
		entries: make(map[string]hashCacheEntry),
	}

	data, err := os.ReadFile(cache.path)
	if err != nil {
		if os.IsNotExist(err) {
			return cache, nil
		}
		return nil, err
	}
	if len(data) == 0 {
		return cache, nil
	}

	var entries map[string]hashCacheEntry
	if err := json.Unmarshal(data, &entries); err != nil || entries == nil {
		cache.entries = make(map[string]hashCacheEntry)
		return cache, nil
	}
	cache.entries = entries

	return cache, nil
}

func (c *HashCache) Get(path string, fp FileFingerprint) (string, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()

	entry, ok := c.entries[path]
	if !ok {
		return "", false
	}
	if entry.Fingerprint != fp {
		return "", false
	}
	return entry.Hash, true
}

// GetSHA256 returns a cached value only when it has the expected lowercase
// SHA-256 encoding. General Get retains its legacy behavior for CLI callers.
func (c *HashCache) GetSHA256(path string, fp FileFingerprint) (string, bool) {
	value, ok := c.Get(path, fp)
	return value, ok && validSHA256(value)
}

func validSHA256(value string) bool {
	if len(value) != 64 {
		return false
	}
	for _, r := range value {
		if !((r >= '0' && r <= '9') || (r >= 'a' && r <= 'f')) {
			return false
		}
	}
	return true
}

func (c *HashCache) Put(path string, fp FileFingerprint, hash string) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.entries == nil {
		c.entries = make(map[string]hashCacheEntry)
	}

	prev, ok := c.entries[path]
	if ok && prev.Fingerprint == fp && prev.Hash == hash {
		return
	}

	c.entries[path] = hashCacheEntry{
		Fingerprint: fp,
		Hash:        hash,
	}
	c.dirty = true
}

func (c *HashCache) Save() error {
	c.mu.Lock()
	defer c.mu.Unlock()

	if !c.dirty {
		return nil
	}

	data, err := json.MarshalIndent(c.entries, "", "  ")
	if err != nil {
		return err
	}
	if err := core.WriteFileAtomic(c.path, data, 0644); err != nil {
		return err
	}
	c.dirty = false
	return nil
}
