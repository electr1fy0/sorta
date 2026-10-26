package transactions

import (
	"context"
	"testing"
)

func TestInspectDoesNotReportCommittedTransactionsAsInterrupted(t *testing.T) {
	store := testStore(t)
	root := t.TempDir()
	writeFixture(t, root, "source.txt", "safe content")
	plan := movePlan(t, root, "plan", "source.txt", "destination.txt")
	if _, err := store.Apply(context.Background(), plan, selectedIDs(plan), "request", nil); err != nil {
		t.Fatal(err)
	}
	if history, err := store.History(context.Background(), root); err != nil || len(history) != 1 {
		t.Fatalf("history must retain committed record: %+v %v", history, err)
	}
	if pending, err := store.Inspect(context.Background(), root); err != nil || len(pending) != 0 {
		t.Fatalf("healthy transaction reported as interrupted: %+v %v", pending, err)
	}
}
