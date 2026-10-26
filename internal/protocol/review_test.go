package protocol

import (
	"bytes"
	"context"
	"encoding/json"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/electr1fy0/sorta/internal/plans"
)

type blockedTerminalWriter struct {
	mu      sync.Mutex
	output  bytes.Buffer
	started chan struct{}
	release chan struct{}
	once    sync.Once
}

func newBlockedTerminalWriter() *blockedTerminalWriter {
	return &blockedTerminalWriter{started: make(chan struct{}), release: make(chan struct{})}
}

func (w *blockedTerminalWriter) Write(data []byte) (int, error) {
	if bytes.Contains(data, []byte(`"event":"cancelled"`)) {
		w.once.Do(func() {
			close(w.started)
			<-w.release
		})
	}
	w.mu.Lock()
	defer w.mu.Unlock()
	return w.output.Write(data)
}

func (w *blockedTerminalWriter) Bytes() []byte {
	w.mu.Lock()
	defer w.mu.Unlock()
	return append([]byte(nil), w.output.Bytes()...)
}

func TestShutdownAcknowledgementWaitsForBlockedTerminalWrite(t *testing.T) {
	input := append(request("job", "apply", map[string]any{}), request("shutdown", "shutdown", map[string]any{})...)
	writer := newBlockedTerminalWriter()
	server := &Server{Handler: func(ctx context.Context, _ string, _ json.RawMessage, _ func(plans.Progress)) (any, error) {
		<-ctx.Done()
		return nil, ctx.Err()
	}}
	done := make(chan error, 1)
	go func() { done <- server.Serve(context.Background(), bytes.NewReader(input), writer) }()

	select {
	case <-writer.started:
	case <-time.After(5 * time.Second):
		t.Fatal("job terminal write did not start")
	}
	select {
	case err := <-done:
		t.Fatalf("Serve returned before the blocked terminal frame was written: %v", err)
	case <-time.After(25 * time.Millisecond):
	}
	close(writer.release)
	select {
	case err := <-done:
		if err != nil {
			t.Fatalf("Serve() error = %v", err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("Serve did not finish after the terminal writer was released")
	}

	lines := strings.Split(strings.TrimSpace(string(writer.Bytes())), "\n")
	if len(lines) != 2 {
		t.Fatalf("expected job terminal and shutdown acknowledgement, got %q", lines)
	}
	var terminal, shutdown Response
	if err := json.Unmarshal([]byte(lines[0]), &terminal); err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal([]byte(lines[1]), &shutdown); err != nil {
		t.Fatal(err)
	}
	if terminal.RequestID != "job" || terminal.Event != "cancelled" || shutdown.RequestID != "shutdown" || shutdown.Event != "completed" {
		t.Fatalf("shutdown overtook the terminal result: %+v %+v", terminal, shutdown)
	}
}

func TestErrorRedactsAPIKeyAndCredentialBearingEndpointEverywhere(t *testing.T) {
	apiKey := "api-key-secret"
	baseURL := "https://url-user-secret:url-password-secret@example.test/v1?token=query-token-secret&mode=test"
	params := map[string]string{"api_key": " " + apiKey + " ", "base_url": baseURL}
	input := request("secret-echo", "plan", params)
	var output bytes.Buffer
	server := Server{Handler: func(context.Context, string, json.RawMessage, func(plans.Progress)) (any, error) {
		return nil, &plans.Error{
			Code:           "provider-" + apiKey,
			Message:        "request " + baseURL + " rejected " + apiKey,
			OperationID:    "user=url-user-secret token=query-token-secret",
			RecoveryAction: "retry with url-password-secret",
		}
	}}
	if err := server.Serve(context.Background(), bytes.NewReader(input), &output); err != nil {
		t.Fatalf("Serve() error = %v", err)
	}
	encoded := output.String()
	for _, secret := range []string{apiKey, baseURL, "url-user-secret", "url-password-secret", "query-token-secret"} {
		if strings.Contains(encoded, secret) {
			t.Errorf("response leaked %q: %s", secret, encoded)
		}
	}
	var response Response
	if err := json.Unmarshal(bytes.TrimSpace(output.Bytes()), &response); err != nil {
		t.Fatal(err)
	}
	if response.Event != "failed" || response.Error == nil {
		t.Fatalf("expected typed failed response, got %+v", response)
	}
}
