package ops

import (
	"errors"
	"testing"

	"github.com/electr1fy0/sorta/internal/core"
)

func TestReporter_Report(t *testing.T) {
	r := &Reporter{}

	// 1. With error
	r.Report(core.FileOperation{}, errors.New("some error"))

	// 2. OpRename / OpMove same dir
	r.Report(core.FileOperation{
		OpType:   core.OpRename,
		File:     core.FileEntry{SourcePath: "/dir/old.txt", Size: 100},
		DestPath: "/dir/new.txt",
		Size:     100,
	}, nil)

	// 3. OpMove different dir
	r.Report(core.FileOperation{
		OpType:   core.OpMove,
		File:     core.FileEntry{SourcePath: "/dir1/doc.pdf", Size: 2048},
		DestPath: "/dir2/doc.pdf",
		Size:     2048,
	}, nil)

	// 4. OpDelete
	r.Report(core.FileOperation{
		OpType: core.OpDelete,
		File:   core.FileEntry{SourcePath: "/dir/junk.tmp", Size: 50},
		Size:   50,
	}, nil)

	// 5. OpSkip (default branch in switch)
	r.Report(core.FileOperation{
		OpType: core.OpSkip,
		File:   core.FileEntry{SourcePath: "/dir/keep.txt"},
	}, nil)
}
