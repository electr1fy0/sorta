package llm

import (
	"context"
)

// DefaultModel is the default LLM model used for agentic operations.
const DefaultModel = "openai/gpt-oss-20b"

// Request encapsulates the model, system prompt, and user prompt for an LLM query.
type Request struct {
	Model        string
	SystemPrompt string
	UserPrompt   string
}

// Client defines the interface for executing LLM completion requests.
type Client interface {
	Run(ctx context.Context, req Request) (string, error)
}
