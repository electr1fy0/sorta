// Package protocol implements the desktop helper's bounded NDJSON transport.
package protocol

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/url"
	"os"
	"strings"
	"sync"
	"unicode/utf8"

	"github.com/electr1fy0/sorta/internal/plans"
)

const Version = 1
const MaxFrameBytes = 1 << 20

type Request struct {
	ProtocolVersion int             `json:"protocol_version"`
	RequestID       string          `json:"request_id"`
	Method          string          `json:"method"`
	Params          json.RawMessage `json:"params"`
}

type Response struct {
	ProtocolVersion int          `json:"protocol_version"`
	RequestID       string       `json:"request_id"`
	JobID           string       `json:"job_id,omitempty"`
	Seq             int          `json:"seq"`
	Event           string       `json:"event"`
	Stage           string       `json:"stage,omitempty"`
	Completed       int          `json:"completed,omitempty"`
	Total           int          `json:"total,omitempty"`
	FilesSeen       int          `json:"files_seen,omitempty"`
	Message         string       `json:"message,omitempty"`
	Result          any          `json:"result,omitempty"`
	Error           *plans.Error `json:"error,omitempty"`
}

// Handler performs a single request. Only one handler runs at a time; cancel,
// hello and shutdown are managed by Server so cancellation remains responsive.
type Handler func(context.Context, string, json.RawMessage, func(plans.Progress)) (any, error)

type Server struct {
	Handler Handler
	Build   string
}

type inbound struct {
	request Request
	err     error
}

// Decode rejects trailing JSON and unknown fields to catch contract mistakes.
func Decode(raw []byte, destination any) error {
	trimmed := bytes.TrimSpace(raw)
	if !utf8.Valid(raw) {
		return &plans.Error{Code: "invalid_request", Message: "Request must contain valid UTF-8"}
	}
	if len(trimmed) == 0 || trimmed[0] != '{' {
		return invalid("Expected a JSON object")
	}
	if err := uniqueKeys(json.NewDecoder(bytes.NewReader(raw)), 0); err != nil {
		return invalid("Duplicate fields or excessive nesting in request")
	}
	decoder := json.NewDecoder(bytes.NewReader(raw))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(destination); err != nil {
		return &plans.Error{Code: "invalid_request", Message: "Invalid request parameters"}
	}
	if err := decoder.Decode(new(any)); err != io.EOF {
		return &plans.Error{Code: "invalid_request", Message: "Expected exactly one JSON object"}
	}
	return nil
}

func uniqueKeys(decoder *json.Decoder, depth int) error {
	if depth > 64 {
		return errors.New("nesting limit")
	}
	token, err := decoder.Token()
	if err != nil {
		return err
	}
	delimiter, container := token.(json.Delim)
	if !container {
		return nil
	}
	if delimiter == '{' {
		seen := make(map[string]bool)
		for decoder.More() {
			key, err := decoder.Token()
			if err != nil {
				return err
			}
			name, ok := key.(string)
			if !ok || seen[name] {
				return errors.New("duplicate field")
			}
			seen[name] = true
			if err := uniqueKeys(decoder, depth+1); err != nil {
				return err
			}
		}
	} else if delimiter == '[' {
		for decoder.More() {
			if err := uniqueKeys(decoder, depth+1); err != nil {
				return err
			}
		}
	} else {
		return errors.New("unexpected delimiter")
	}
	_, err = decoder.Token()
	return err
}

// Serve reads until shutdown, EOF or cancellation. It cancels and waits for any
// active job before returning, allowing the transaction engine to roll back.
func (s *Server) Serve(parent context.Context, input io.Reader, output io.Writer) error {
	ctx, stop := context.WithCancel(parent)
	defer stop()
	if closer, ok := input.(io.Closer); ok {
		defer closer.Close()
	}
	var jobs sync.WaitGroup
	defer jobs.Wait()
	lines := make(chan inbound)
	go func() {
		defer close(lines)
		scanner := bufio.NewScanner(input)
		scanner.Buffer(make([]byte, 4096), MaxFrameBytes)
		for scanner.Scan() {
			line := scanner.Bytes()
			if len(bytes.TrimSpace(line)) == 0 {
				continue
			}
			var item inbound
			item.err = Decode(line, &item.request)
			select {
			case lines <- item:
			case <-ctx.Done():
				return
			}
		}
		if err := scanner.Err(); err != nil {
			select {
			case lines <- inbound{err: &plans.Error{Code: "frame_too_large", Message: "Request frame exceeds the transport limit or could not be read"}}:
			case <-ctx.Done():
			}
		}
	}()

	var writeMu sync.Mutex
	var outputErr error
	emit := func(response Response) {
		writeMu.Lock()
		defer writeMu.Unlock()
		if outputErr != nil {
			return
		}
		response.ProtocolVersion = Version
		encoded, err := json.Marshal(response)
		if err == nil && len(encoded) >= MaxFrameBytes {
			response.Result = nil
			response.Event = "failed"
			response.Error = &plans.Error{Code: "result_too_large", Message: "Response exceeds the transport limit; use smaller pages"}
			encoded, err = json.Marshal(response)
		}
		if err == nil {
			encoded = append(encoded, '\n')
			var n int
			n, err = output.Write(encoded)
			if err == nil && n != len(encoded) {
				err = io.ErrShortWrite
			}
		}
		if err != nil {
			outputErr = err
			stop()
		}
	}
	fail := func(id, code, message string) {
		emit(Response{RequestID: id, Seq: 1, Event: "failed", Error: &plans.Error{Code: code, Message: message}})
	}
	var activeCancel context.CancelFunc
	var activeID string
	var finished chan struct{}
	seen := make(map[string]struct{})
	var order []string
	wait := func() {
		if activeCancel != nil {
			activeCancel()
			<-finished
		}
		// The job slot is released before writing its terminal frame so the
		// next request never races a stale busy flag. Shutdown must additionally
		// wait for that write before sending its own acknowledgement.
		jobs.Wait()
	}
	for {
		select {
		case <-ctx.Done():
			wait()
			writeMu.Lock()
			err := outputErr
			writeMu.Unlock()
			if err != nil {
				return err
			}
			return parent.Err()
		case <-finished:
			activeCancel = nil
			activeID = ""
			finished = nil
		case item, ok := <-lines:
			if !ok {
				wait()
				writeMu.Lock()
				err := outputErr
				writeMu.Unlock()
				return err
			}
			request := item.request
			if item.err != nil {
				var pe *plans.Error
				if errors.As(item.err, &pe) {
					fail(request.RequestID, pe.Code, pe.Message)
				} else {
					fail(request.RequestID, "invalid_request", "Invalid request")
				}
				continue
			}
			if request.RequestID == "" || len(request.RequestID) > 128 || strings.ContainsAny(request.RequestID, "\x00\r\n") {
				fail("", "invalid_request", "A request_id of 1–128 bytes is required")
				continue
			}
			if request.ProtocolVersion != Version {
				fail(request.RequestID, "version_mismatch", "This helper requires protocol version 1")
				continue
			}
			if _, duplicate := seen[request.RequestID]; duplicate {
				fail(request.RequestID, "duplicate_request", "Use a new request_id; apply retries must reuse the idempotency_key")
				continue
			}
			seen[request.RequestID] = struct{}{}
			order = append(order, request.RequestID)
			if len(order) > 4096 {
				delete(seen, order[0])
				order = order[1:]
			}
			if len(request.Params) == 0 {
				request.Params = json.RawMessage(`{}`)
			}
			switch request.Method {
			case "hello":
				if err := Decode(request.Params, &struct{}{}); err != nil {
					fail(request.RequestID, "invalid_request", "hello takes no parameters")
					continue
				}
				emit(Response{RequestID: request.RequestID, Seq: 1, Event: "completed", Result: map[string]any{"protocol_version": Version, "engine_version": s.Build, "capabilities": []string{"rules", "rename", "duplicates", "goal", "ai_rename", "history", "undo", "recovery", "config", "pagination"}}})
			case "cancel":
				var target struct {
					RequestID string `json:"request_id"`
					JobID     string `json:"job_id"`
				}
				if err := Decode(request.Params, &target); err != nil {
					fail(request.RequestID, "invalid_request", "Invalid cancellation target")
					continue
				}
				requested := activeCancel != nil && (target.RequestID == "" || target.RequestID == activeID) && (target.JobID == "" || target.JobID == activeID)
				if requested {
					activeCancel()
				}
				emit(Response{RequestID: request.RequestID, Seq: 1, Event: "completed", Result: map[string]bool{"cancel_requested": requested}})
			case "shutdown":
				if err := Decode(request.Params, &struct{}{}); err != nil {
					fail(request.RequestID, "invalid_request", "shutdown takes no parameters")
					continue
				}
				wait()
				emit(Response{RequestID: request.RequestID, Seq: 1, Event: "completed", Result: struct{}{}})
				writeMu.Lock()
				err := outputErr
				writeMu.Unlock()
				return err
			default:
				// Drain an already-finished job before checking busy. A fast next
				// request must not race with the select receiving its completion.
				if finished != nil {
					select {
					case <-finished:
						activeCancel, activeID, finished = nil, "", nil
					default:
					}
				}
				if activeCancel != nil {
					fail(request.RequestID, "busy", "Another job is active; cancel it or wait for completion")
					continue
				}
				jobCtx, cancel := context.WithCancel(ctx)
				activeCancel, activeID = cancel, request.RequestID
				finished = make(chan struct{})
				done := finished
				jobs.Add(1)
				go func(req Request) {
					defer jobs.Done()
					var doneOnce sync.Once
					markDone := func() { doneOnce.Do(func() { close(done) }) }
					defer markDone()
					defer cancel()
					sequence := 0
					sealed := false
					var eventMu sync.Mutex
					send := func(response Response) {
						eventMu.Lock()
						defer eventMu.Unlock()
						if sealed {
							return
						}
						if response.Event != "progress" {
							sealed = true
							markDone()
						}
						sequence++
						response.RequestID, response.JobID, response.Seq = req.RequestID, req.RequestID, sequence
						emit(response)
					}
					progress := func(p plans.Progress) {
						send(Response{Event: "progress", Stage: p.Stage, Completed: p.Completed, Total: p.Total, FilesSeen: p.FilesSeen, Message: p.Message})
					}
					var result any
					var err error
					if s.Handler == nil {
						err = &plans.Error{Code: "unknown_method", Message: "Unsupported method"}
					} else {
						result, err = invoke(s.Handler, jobCtx, req.Method, req.Params, progress)
					}
					if err != nil {
						pe := &plans.Error{Code: "engine_error", Message: "The engine could not complete this request"}
						var typed *plans.Error
						if errors.As(err, &typed) {
							copy := *typed
							pe = &copy
						} else if errors.Is(err, context.DeadlineExceeded) {
							pe = &plans.Error{Code: "timeout", Message: "The request timed out; try again or cancel the operation", RecoveryAction: "retry"}
						} else if errors.Is(err, os.ErrPermission) {
							pe = &plans.Error{Code: "permission_denied", Message: "Sorta cannot access one of the selected files or folders", RecoveryAction: "choose_folder_again"}
						} else if errors.Is(err, os.ErrNotExist) {
							pe = &plans.Error{Code: "file_unavailable", Message: "A file or folder is no longer available; reconnect it or analyze again", RecoveryAction: "analyze_again"}
						}
						event := "failed"
						if errors.Is(err, context.Canceled) || pe.Code == "cancelled" {
							event = "cancelled"
							pe.Code = "cancelled"
							pe.Message = "Operation cancelled"
						}
						// Provider errors may echo a secret. Never log request params.
						for _, secret := range secrets(req.Params) {
							pe.Code = strings.ReplaceAll(pe.Code, secret, "[redacted]")
							pe.Message = strings.ReplaceAll(pe.Message, secret, "[redacted]")
							pe.OperationID = strings.ReplaceAll(pe.OperationID, secret, "[redacted]")
							pe.RecoveryAction = strings.ReplaceAll(pe.RecoveryAction, secret, "[redacted]")
						}
						if len(pe.Message) > 4096 {
							pe.Message = pe.Message[:4096]
						}
						send(Response{Event: event, Error: pe})
					} else {
						send(Response{Event: "completed", Result: result})
					}
				}(request)
			}
		}
	}
}

func secrets(params json.RawMessage) []string {
	var credentials struct {
		APIKey  string `json:"api_key"`
		BaseURL string `json:"base_url"`
	}
	_ = json.Unmarshal(params, &credentials)
	var values []string
	add := func(value string) {
		if value != "" {
			values = append(values, value)
		}
	}
	add(credentials.APIKey)
	if strings.TrimSpace(credentials.APIKey) != credentials.APIKey {
		add(strings.TrimSpace(credentials.APIKey))
	}
	add(credentials.BaseURL)
	if endpoint, err := url.Parse(credentials.BaseURL); err == nil {
		if endpoint.User != nil {
			add(endpoint.User.Username())
			password, _ := endpoint.User.Password()
			add(password)
		}
		for key, items := range endpoint.Query() {
			lower := strings.ToLower(key)
			if strings.Contains(lower, "key") || strings.Contains(lower, "token") || strings.Contains(lower, "secret") || strings.Contains(lower, "password") {
				for _, value := range items {
					add(value)
				}
			}
		}
	}
	return values
}

func invoke(handler Handler, ctx context.Context, method string, params json.RawMessage, sink func(plans.Progress)) (result any, err error) {
	defer func() {
		if recover() != nil {
			result = nil
			err = &plans.Error{Code: "engine_error", Message: "The engine stopped this request unexpectedly; inspect recovery before applying again"}
		}
	}()
	return handler(ctx, method, params, sink)
}

func invalid(message string) error { return &plans.Error{Code: "invalid_request", Message: message} }

func unknown(method string) error {
	return &plans.Error{Code: "unknown_method", Message: fmt.Sprintf("Unsupported method %q", method)}
}
