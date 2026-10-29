package protocol

import (
	"bytes"
	"context"
	"encoding/json"
	"strings"
	"testing"

	"github.com/electr1fy0/sorta/internal/plans"
)

func TestShutdownWaitsForTerminalUnderRepeatedCancellation(t *testing.T) {
	for i := 0; i < 10000; i++ {
		input := append(request("job", "plan", map[string]any{}), request("stop", "shutdown", map[string]any{})...)
		var out bytes.Buffer
		h := Handler(func(ctx context.Context, _ string, _ json.RawMessage, _ func(plans.Progress)) (any, error) {
			<-ctx.Done()
			return nil, ctx.Err()
		})
		if err := (&Server{Handler: h}).Serve(context.Background(), bytes.NewReader(input), &out); err != nil {
			t.Fatal(err)
		}
		lines := strings.Split(strings.TrimSpace(out.String()), "\n")
		if len(lines) != 2 {
			t.Fatalf("iteration %d lines=%q", i, lines)
		}
		var first Response
		if err := json.Unmarshal([]byte(lines[0]), &first); err != nil {
			t.Fatal(err)
		}
		if first.RequestID != "job" {
			t.Fatalf("iteration %d shutdown overtook terminal: %s", i, out.String())
		}
	}
}
