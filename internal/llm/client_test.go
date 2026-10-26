package llm

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net/http"
	"testing"

	"github.com/openai/openai-go/v3/option"
)

type roundTripperFunc func(*http.Request) (*http.Response, error)

func (f roundTripperFunc) RoundTrip(r *http.Request) (*http.Response, error) {
	return f(r)
}

func TestNewClient_MissingKey(t *testing.T) {
	t.Setenv("GROQ_API_KEY", "")
	_, err := NewClient("test-model")
	if err == nil {
		t.Fatal("expected error when GROQ_API_KEY is unset, got nil")
	}
}

func TestNewClient_Success(t *testing.T) {
	t.Setenv("GROQ_API_KEY", "dummy-key")
	t.Setenv("GROQ_BASE_URL", "http://localhost:8080/v1/")
	client, err := NewClient("test-model")
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if client == nil {
		t.Fatal("expected non-nil client")
	}
	if client.defaultModel != "test-model" {
		t.Errorf("defaultModel = %q, want %q", client.defaultModel, "test-model")
	}
}

func TestNewClientWithCredentials_Success(t *testing.T) {
	t.Setenv("GROQ_API_KEY", "")
	t.Setenv("GROQ_BASE_URL", "")

	var authorization string
	transport := roundTripperFunc(func(r *http.Request) (*http.Response, error) {
		authorization = r.Header.Get("Authorization")
		resp := map[string]any{
			"id": "chatcmpl-explicit",
			"choices": []map[string]any{{
				"index":         0,
				"message":       map[string]string{"role": "assistant", "content": `{"ok":true}`},
				"finish_reason": "stop",
			}},
		}
		data, _ := json.Marshal(resp)
		return &http.Response{
			StatusCode: http.StatusOK,
			Header:     http.Header{"Content-Type": []string{"application/json"}},
			Body:       io.NopCloser(bytes.NewReader(data)),
		}, nil
	})
	client, err := NewClientWithCredentials("explicit-model", "  transient-key  ", "http://localhost:8080/v1/", option.WithHTTPClient(&http.Client{Transport: transport}))
	if err != nil {
		t.Fatalf("NewClientWithCredentials failed: %v", err)
	}
	if _, err := client.Run(context.Background(), Request{SystemPrompt: "sys", UserPrompt: "usr"}); err != nil {
		t.Fatalf("Run failed: %v", err)
	}
	if authorization != "Bearer transient-key" {
		t.Fatalf("Authorization = %q, want transient credential", authorization)
	}
}

func TestNewClientWithCredentials_RejectsEmptyKey(t *testing.T) {
	if _, err := NewClientWithCredentials("model", " \t", ""); err == nil {
		t.Fatal("expected an error for an empty credential")
	}
}

func TestPlannerClient_Run_Success(t *testing.T) {
	t.Setenv("GROQ_API_KEY", "dummy-key")

	mockTransport := roundTripperFunc(func(r *http.Request) (*http.Response, error) {
		resp := map[string]any{
			"id": "chatcmpl-123",
			"choices": []map[string]any{
				{
					"index": 0,
					"message": map[string]string{
						"role":    "assistant",
						"content": `{"filenames": ["renamed1.txt", "renamed2.txt"]}`,
					},
					"finish_reason": "stop",
				},
			},
		}
		data, _ := json.Marshal(resp)
		return &http.Response{
			StatusCode: http.StatusOK,
			Header:     http.Header{"Content-Type": []string{"application/json"}},
			Body:       io.NopCloser(bytes.NewReader(data)),
		}, nil
	})

	httpClient := &http.Client{Transport: mockTransport}
	client, err := NewClient("default-model", option.WithHTTPClient(httpClient))
	if err != nil {
		t.Fatalf("NewClient failed: %v", err)
	}

	// Test 1: Explicit model
	got, err := client.Run(context.Background(), Request{
		Model:        "custom-model",
		SystemPrompt: "sys",
		UserPrompt:   "usr",
	})
	if err != nil {
		t.Fatalf("Run failed: %v", err)
	}
	want := `{"filenames": ["renamed1.txt", "renamed2.txt"]}`
	if got != want {
		t.Errorf("got %q, want %q", got, want)
	}

	// Test 2: Fallback to default model (Model is empty)
	got2, err := client.Run(context.Background(), Request{
		SystemPrompt: "sys",
		UserPrompt:   "usr",
	})
	if err != nil {
		t.Fatalf("Run with default model failed: %v", err)
	}
	if got2 != want {
		t.Errorf("got %q, want %q", got2, want)
	}
}

func TestPlannerClient_Run_EmptyChoices(t *testing.T) {
	t.Setenv("GROQ_API_KEY", "dummy-key")

	mockTransport := roundTripperFunc(func(r *http.Request) (*http.Response, error) {
		resp := map[string]any{
			"id":      "chatcmpl-123",
			"choices": []map[string]any{},
		}
		data, _ := json.Marshal(resp)
		return &http.Response{
			StatusCode: http.StatusOK,
			Header:     http.Header{"Content-Type": []string{"application/json"}},
			Body:       io.NopCloser(bytes.NewReader(data)),
		}, nil
	})

	httpClient := &http.Client{Transport: mockTransport}
	client, err := NewClient("default-model", option.WithHTTPClient(httpClient))
	if err != nil {
		t.Fatalf("NewClient failed: %v", err)
	}

	_, err = client.Run(context.Background(), Request{
		SystemPrompt: "sys",
		UserPrompt:   "usr",
	})
	if err == nil {
		t.Fatal("expected error for empty choices, got nil")
	}
}

func TestPlannerClient_Run_ServerError(t *testing.T) {
	t.Setenv("GROQ_API_KEY", "dummy-key")

	mockTransport := roundTripperFunc(func(r *http.Request) (*http.Response, error) {
		return &http.Response{
			StatusCode: http.StatusInternalServerError,
			Header:     http.Header{"Content-Type": []string{"application/json"}},
			Body:       io.NopCloser(bytes.NewReader([]byte(`{"error": {"message": "internal error"}}`))),
		}, nil
	})

	httpClient := &http.Client{Transport: mockTransport}
	client, err := NewClient("default-model", option.WithHTTPClient(httpClient))
	if err != nil {
		t.Fatalf("NewClient failed: %v", err)
	}

	_, err = client.Run(context.Background(), Request{
		SystemPrompt: "sys",
		UserPrompt:   "usr",
	})
	if err == nil {
		t.Fatal("expected error for HTTP 500, got nil")
	}
}
