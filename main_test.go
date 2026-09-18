package main

import (
	"path/filepath"
	"testing"

	"github.com/electr1fy0/sorta/cmd"
)

func TestAppMain(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("HOME", dir)
	t.Setenv("SORTA_DIR", filepath.Join(dir, ".sorta"))
	cmd.ResetFlags()
	cmd.RootCmd().SetArgs([]string{"version"})
	main()
}
