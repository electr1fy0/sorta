package plans

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"os"
	"path/filepath"
	"testing"
)

func TestSnapshotReturnsMetadataAndRequestedContentHash(t *testing.T) {
	name := filepath.Join(t.TempDir(), "sample.txt")
	contents := []byte("stable file contents\n")
	if err := os.WriteFile(name, contents, 0640); err != nil {
		t.Fatal(err)
	}
	withoutHash, err := Snapshot(name, false)
	if err != nil {
		t.Fatal(err)
	}
	if withoutHash.Size != int64(len(contents)) || withoutHash.SHA256 != "" {
		t.Fatalf("metadata-only snapshot = %+v", withoutHash)
	}
	withHash, err := Snapshot(name, true)
	if err != nil {
		t.Fatal(err)
	}
	digest := sha256.Sum256(contents)
	if withHash.Size != int64(len(contents)) || withHash.SHA256 != hex.EncodeToString(digest[:]) {
		t.Fatalf("content snapshot = %+v", withHash)
	}
	if withHash.Device != withoutHash.Device || withHash.Inode != withoutHash.Inode || withHash.ModTime != withoutHash.ModTime {
		t.Fatalf("hashing changed object identity: before=%+v after=%+v", withoutHash, withHash)
	}
}

func TestSnapshotContextStopsHashingWhenCancelled(t *testing.T) {
	name := filepath.Join(t.TempDir(), "large.bin")
	file, err := os.Create(name)
	if err != nil {
		t.Fatal(err)
	}
	chunk := make([]byte, 1024*1024)
	for i := 0; i < 4; i++ {
		if _, err := file.Write(chunk); err != nil {
			_ = file.Close()
			t.Fatal(err)
		}
	}
	if err := file.Close(); err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	if _, err := SnapshotContext(ctx, name, true); !errors.Is(err, context.Canceled) {
		t.Fatalf("SnapshotContext cancellation error = %v", err)
	}
}

func TestSnapshotRejectsSymbolicLink(t *testing.T) {
	dir := t.TempDir()
	target := filepath.Join(dir, "target.txt")
	link := filepath.Join(dir, "link.txt")
	if err := os.WriteFile(target, []byte("target"), 0600); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(target, link); err != nil {
		t.Skipf("cannot create symlink in test environment: %v", err)
	}
	if _, err := Snapshot(link, true); !IsCode(err, "unsupported_symlink") {
		t.Fatalf("Snapshot on symlink error = %v", err)
	}
}
