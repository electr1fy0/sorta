package llm

import (
	"context"
	"fmt"
	"os"
	"strings"

	"github.com/openai/openai-go/v3"
	"github.com/openai/openai-go/v3/option"
)

// PlannerClient communicates with Groq via an OpenAI-compatible API.
type PlannerClient struct {
	client       *openai.Client
	defaultModel string
}

// NewClient initializes a new PlannerClient using GROQ_API_KEY, an optional GROQ_BASE_URL,
// and optional custom openai request options.
func NewClient(model string, opts ...option.RequestOption) (*PlannerClient, error) {
	key := strings.TrimSpace(os.Getenv("GROQ_API_KEY"))
	if key == "" {
		return nil, fmt.Errorf("missing API credentials: set GROQ_API_KEY")
	}

	baseURL := strings.TrimSpace(os.Getenv("GROQ_BASE_URL"))
	return NewClientWithCredentials(model, key, baseURL, opts...)
}

// NewClientWithCredentials constructs a planner client with explicitly supplied
// credentials. Callers that receive credentials from a secure store should pass
// them here instead of placing them in the process environment.
func NewClientWithCredentials(model, key, baseURL string, opts ...option.RequestOption) (*PlannerClient, error) {
	key = strings.TrimSpace(key)
	if key == "" {
		return nil, fmt.Errorf("missing API credentials")
	}

	baseURL = strings.TrimSpace(baseURL)
	if baseURL == "" {
		baseURL = "https://api.groq.com/openai/v1/"
	}

	allOpts := []option.RequestOption{
		option.WithAPIKey(key),
		option.WithBaseURL(baseURL),
	}
	allOpts = append(allOpts, opts...)

	client := openai.NewClient(allOpts...)

	return &PlannerClient{
		client:       &client,
		defaultModel: model,
	}, nil
}

func (c *PlannerClient) Run(ctx context.Context, req Request) (string, error) {
	model := req.Model
	if strings.TrimSpace(req.Model) == "" {
		model = c.defaultModel
	}

	params := openai.ChatCompletionNewParams{
		Model: openai.ChatModel(model),
		Messages: []openai.ChatCompletionMessageParamUnion{
			openai.SystemMessage(req.SystemPrompt),
			openai.UserMessage(req.UserPrompt),
		},
		ResponseFormat: openai.ChatCompletionNewParamsResponseFormatUnion{
			OfJSONObject: &openai.ResponseFormatJSONObjectParam{
				Type: "json_object",
			},
		},
	}

	resp, err := c.client.Chat.Completions.New(ctx, params)
	if err != nil {
		return "", fmt.Errorf("failed to create chat completion: %w", err)
	}

	if len(resp.Choices) == 0 {
		return "", fmt.Errorf("planner returned no choices")
	}

	return strings.TrimSpace(resp.Choices[0].Message.Content), nil
}
