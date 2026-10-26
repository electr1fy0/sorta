package plans

import "testing"

func TestOrganizationRootCannotReorganizeItsOwnRecoveryStore(t *testing.T) {
	for _, root := range []string{"/tmp/project/.sorta", "/tmp/project/.sorta/holding/id", "/tmp/project/.SORTA/transactions/id"} {
		if err := ValidateOrganizationRoot(root); err == nil {
			t.Fatalf("reserved root accepted: %s", root)
		}
	}
	for _, root := range []string{"/tmp/project", "/tmp/sorta", "/tmp/project/.sorta-backup"} {
		if err := ValidateOrganizationRoot(root); err != nil {
			t.Fatalf("ordinary root rejected: %s: %v", root, err)
		}
	}
}
