package transactions

import (
	"errors"
	"fmt"
	"testing"

	"github.com/electr1fy0/sorta/internal/plans"
)

func TestDarwinVolumeClassifier(t *testing.T) {
	for _, filesystem := range []string{"apfs", "hfs", "hfs+", "APFS"} {
		if err := validateDarwinVolumeFacts(true, filesystem); err != nil {
			t.Errorf("local %q rejected: %v", filesystem, err)
		}
	}
	for _, tc := range []struct {
		local      bool
		filesystem string
	}{
		{false, "apfs"},
		{true, "nfs"},
		{true, "exfat"},
	} {
		err := validateDarwinVolumeFacts(tc.local, tc.filesystem)
		var planErr *plans.Error
		if !errors.As(err, &planErr) {
			t.Errorf("local=%v fs=%q error = %v, want unsupported volume", tc.local, tc.filesystem, err)
		} else if planErr.Code != "unsupported_volume" {
			t.Errorf("local=%v fs=%q error code = %q, want unsupported_volume", tc.local, tc.filesystem, planErr.Code)
		}
	}
}

func TestDarwinRootVolumeUsesInjectedClassifier(t *testing.T) {
	wantRoot := "/selected/root"
	called := false
	err := validateDarwinRootVolumeWith(wantRoot, func(root string) (bool, string, error) {
		called = true
		if root != wantRoot {
			return false, "", fmt.Errorf("inspected %q, want %q", root, wantRoot)
		}
		return false, "apfs", nil
	})
	if !called {
		t.Fatal("volume classifier was not called")
	}
	var planErr *plans.Error
	if !errors.As(err, &planErr) || planErr.Code != "unsupported_volume" {
		t.Fatalf("error = %v, want unsupported_volume", err)
	}
}

func TestLinuxVolumeClassifier(t *testing.T) {
	for _, filesystem := range []uint64{0x6969, 0xff534d42, 0xfe534d42} {
		if err := validateLinuxVolumeType(filesystem); err == nil {
			t.Errorf("network filesystem %#x accepted", filesystem)
		}
	}
	for _, filesystem := range []uint64{0x794c7630, 0xef53, 0x01021997} { // overlayfs, ext4, 9p (not classified here)
		if err := validateLinuxVolumeType(filesystem); err != nil {
			t.Errorf("filesystem %#x unexpectedly rejected: %v", filesystem, err)
		}
	}
}
