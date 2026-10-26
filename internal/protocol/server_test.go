package protocol

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/electr1fy0/sorta/internal/plans"
)

func request(id, method string, params any) []byte {
	encoded, _ := json.Marshal(map[string]any{"protocol_version": Version, "request_id": id, "method": method, "params": params})
	return append(encoded, '\n')
}

type harness struct {
	in   *io.PipeWriter
	out  *bufio.Reader
	done chan error
}

func runServer(t *testing.T, handler Handler) *harness {
	t.Helper()
	input, writer := io.Pipe()
	reader, output := io.Pipe()
	done := make(chan error, 1)
	ctx, stop := context.WithCancel(context.Background())
	go func() { done <- (&Server{Handler: handler, Build: "test"}).Serve(ctx, input, output); output.Close() }()
	t.Cleanup(func() {
		stop()
		writer.Close()
		reader.Close()
		select {
		case <-done:
		case <-time.After(5 * time.Second):
			t.Error("server did not shut down")
		}
	})
	return &harness{writer, bufio.NewReader(reader), done}
}

func (h *harness) send(t *testing.T, id, method string, params any) {
	t.Helper()
	if _, err := h.in.Write(request(id, method, params)); err != nil {
		t.Fatal(err)
	}
}

func (h *harness) receive(t *testing.T) Response {
	t.Helper()
	type readResult struct {
		line []byte
		err  error
	}
	read := make(chan readResult, 1)
	go func() { line, err := h.out.ReadBytes('\n'); read <- readResult{line, err} }()
	select {
	case result := <-read:
		if result.err != nil {
			t.Fatal(result.err)
		}
		var response Response
		if err := json.Unmarshal(result.line, &response); err != nil {
			t.Fatalf("invalid response %q: %v", result.line, err)
		}
		return response
	case <-time.After(5 * time.Second):
		t.Fatal("timed out waiting for protocol response")
		return Response{}
	}
}

func TestHelloAndProgress(t *testing.T) {
	h := runServer(t, func(ctx context.Context, method string, params json.RawMessage, sink func(plans.Progress)) (any, error) {
		sink(plans.Progress{Stage: "discovery", FilesSeen: 7})
		return map[string]string{"answer": "ok"}, nil
	})
	h.send(t, "hello", "hello", map[string]any{})
	if response := h.receive(t); response.Event != "completed" || response.ProtocolVersion != Version {
		t.Fatalf("bad hello: %+v", response)
	}
	h.send(t, "plan", "plan", map[string]any{})
	p := h.receive(t)
	end := h.receive(t)
	if p.Event != "progress" || p.FilesSeen != 7 || p.Seq != 1 || end.Event != "completed" || end.Seq != 2 || end.JobID != "plan" {
		t.Fatalf("wrong event stream: %+v %+v", p, end)
	}
	// Completion must release the job slot before the client sends its next request.
	for i := 0; i < 30; i++ {
		id := strings.Repeat("a", i+1)
		h.send(t, id, "history", map[string]any{})
		h.receive(t)
		if r := h.receive(t); r.Event != "completed" {
			t.Fatalf("next request raced completion: %+v", r)
		}
	}
}

func TestBusyAndTargetedCancellation(t *testing.T) {
	started := make(chan struct{})
	h := runServer(t, func(ctx context.Context, _ string, _ json.RawMessage, _ func(plans.Progress)) (any, error) {
		close(started)
		<-ctx.Done()
		return nil, ctx.Err()
	})
	h.send(t, "job", "plan", map[string]any{})
	<-started
	h.send(t, "second", "history", map[string]any{})
	if r := h.receive(t); r.Error == nil || r.Error.Code != "busy" {
		t.Fatalf("wanted busy: %+v", r)
	}
	h.send(t, "wrong", "cancel", map[string]any{"job_id": "different"})
	if r := h.receive(t); r.Event != "completed" {
		t.Fatal(r)
	}
	h.send(t, "stop", "cancel", map[string]any{"request_id": "job"})
	a, b := h.receive(t), h.receive(t)
	if a.Event != "cancelled" && b.Event != "cancelled" {
		t.Fatalf("no cancelled result: %+v %+v", a, b)
	}
}

func TestDecodeRejectsAdversarialFrames(t *testing.T) {
	cases := []string{`null`, `[]`, `"x"`, `{}`, `{"protocol_version":2,"request_id":"r","method":"hello","params":{}}`, `{"protocol_version":1,"request_id":"r","request_id":"other","method":"hello","params":{}}`, `{"protocol_version":1,"request_id":"r","method":"hello","params":{"secret":1}}`, `{"protocol_version":1,"request_id":"r","method":"hello","params":{}} {}`, `{"protocol_version":1,"request_id":"r","method":"hello","params":{},"unknown":1}`}
	for _, input := range cases {
		t.Run(input, func(t *testing.T) {
			h := runServer(t, nil)
			if _, err := h.in.Write([]byte(input + "\n")); err != nil {
				t.Fatal(err)
			}
			r := h.receive(t)
			if r.Event != "failed" || r.Error == nil {
				t.Fatalf("accepted malformed input: %+v", r)
			}
		})
	}
	var destination struct {
		Params any `json:"params"`
	}
	for _, raw := range []string{`{"params":{"a":1,"a":2}}`, `{"params":` + strings.Repeat("[", 70) + `0` + strings.Repeat("]", 70) + `}`, "{\"params\":\"" + string([]byte{0xff}) + "\"}"} {
		if err := Decode([]byte(raw), &destination); err == nil {
			t.Fatalf("accepted invalid frame: %q", raw)
		}
	}
}

func TestDuplicateRequestAndUnknownMethod(t *testing.T) {
	h := runServer(t, nil)
	h.send(t, "r", "hello", map[string]any{})
	h.receive(t)
	h.send(t, "r", "hello", map[string]any{})
	if r := h.receive(t); r.Error.Code != "duplicate_request" {
		t.Fatal(r)
	}
	h.send(t, "unknown", "not-a-method", map[string]any{})
	if r := h.receive(t); r.Error.Code != "unknown_method" {
		t.Fatal(r)
	}
}

func TestSecretRedactionPanicAndLargeResult(t *testing.T) {
	for _, scenario := range []string{"secret", "panic", "large"} {
		t.Run(scenario, func(t *testing.T) {
			h := runServer(t, func(context.Context, string, json.RawMessage, func(plans.Progress)) (any, error) {
				switch scenario {
				case "secret":
					return nil, &plans.Error{Code: "provider_error", Message: "credential secret-key rejected"}
				case "panic":
					panic("secret-key")
				default:
					return strings.Repeat("x", MaxFrameBytes), nil
				}
			})
			h.send(t, "r", "plan", map[string]string{"api_key": "secret-key"})
			r := h.receive(t)
			encoded, _ := json.Marshal(r)
			if r.Event != "failed" || bytes.Contains(encoded, []byte("secret-key")) {
				t.Fatalf("unsafe result: %.200s", encoded)
			}
			if scenario == "large" && r.Error.Code != "result_too_large" {
				t.Fatal(r)
			}
		})
	}
}

func TestPartialAndMultipleFrames(t *testing.T) {
	h := runServer(t, nil)
	frame := request("one", "hello", map[string]any{})
	for _, chunk := range [][]byte{frame[:8], frame[8:19], frame[19:]} {
		if _, err := h.in.Write(chunk); err != nil {
			t.Fatal(err)
		}
	}
	if r := h.receive(t); r.RequestID != "one" {
		t.Fatal(r)
	}
	frames := append(request("two", "hello", map[string]any{}), request("three", "hello", map[string]any{})...)
	if _, err := h.in.Write(frames); err != nil {
		t.Fatal(err)
	}
	if a, b := h.receive(t), h.receive(t); a.RequestID != "two" || b.RequestID != "three" {
		t.Fatal(a, b)
	}
}

type shortWriter struct{}

func (shortWriter) Write(p []byte) (int, error) { return 0, nil }

func TestOutputFailureAndOversizedInput(t *testing.T) {
	err := (&Server{}).Serve(context.Background(), bytes.NewReader(request("hello", "hello", map[string]any{})), shortWriter{})
	if !errors.Is(err, io.ErrShortWrite) {
		t.Fatalf("wanted short write: %v", err)
	}
	var output bytes.Buffer
	input := strings.Repeat("x", MaxFrameBytes+10) + "\n"
	if err := (&Server{}).Serve(context.Background(), strings.NewReader(input), &output); err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(output.String(), "frame_too_large") {
		t.Fatalf("missing frame error: %q", output.String())
	}
}

func TestEOFCancelsAndWaitsForWork(t *testing.T) {
	var stopped atomic.Bool
	input, writer := io.Pipe()
	var output bytes.Buffer
	started := make(chan struct{})
	server := Server{Handler: func(ctx context.Context, _ string, _ json.RawMessage, _ func(plans.Progress)) (any, error) {
		close(started)
		<-ctx.Done()
		stopped.Store(true)
		return nil, ctx.Err()
	}}
	done := make(chan error, 1)
	go func() { done <- server.Serve(context.Background(), input, &output) }()
	writer.Write(request("r", "apply", map[string]any{}))
	<-started
	writer.Close()
	select {
	case err := <-done:
		if err != nil || !stopped.Load() {
			t.Fatal(err, "work not stopped")
		}
	case <-time.After(5 * time.Second):
		t.Fatal("EOF left job running")
	}
	if !strings.Contains(output.String(), `"event":"cancelled"`) {
		t.Fatal(output.String())
	}
}

func FuzzDecode(f *testing.F) {
	f.Add([]byte(`{"protocol_version":1,"request_id":"r","method":"hello","params":{}}`))
	f.Add([]byte(`{"params":{"x":1,"x":2}}`))
	f.Fuzz(func(t *testing.T, data []byte) {
		if len(data) > MaxFrameBytes {
			return
		}
		var r Request
		_ = Decode(data, &r)
	})
}
