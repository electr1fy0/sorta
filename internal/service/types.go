// Package service provides the context-aware organization API used by the
// desktop engine and the command line adapter.
package service

import (
	"context"
	"sync"

	"github.com/electr1fy0/sorta/internal/hash"
	"github.com/electr1fy0/sorta/internal/llm"
	"github.com/electr1fy0/sorta/internal/plans"
	"github.com/electr1fy0/sorta/internal/transactions"
)

// Options configures storage and optional model access. Credentials belong on
// a single Request and are never retained in service state.
type Options struct {
	DataDir          string
	CacheDir         string
	GlobalConfigPath string
	Client           llm.Client
}

// Request describes a plan operation. All paths inside the selected root are
// returned using slash separators.
type Request struct {
	arrivals        map[string]plans.Fingerprint
	Root            string            `json:"root"`
	Mode            string            `json:"mode"`
	Case            string            `json:"case,omitempty"`
	ConfigPath      string            `json:"config_path,omitempty"`
	ConfigText      string            `json:"config_text,omitempty"`
	Instruction     string            `json:"instruction,omitempty"`
	Model           string            `json:"model,omitempty"`
	Hints           []string          `json:"hints,omitempty"`
	Ignore          []string          `json:"ignore,omitempty"`
	RecurseLevel    int               `json:"recurse_level,omitempty"`
	RecurseLevelSet bool              `json:"recurse_level_set,omitempty"`
	Keepers         map[string]string `json:"keepers,omitempty"`
	APIKey          string            `json:"api_key,omitempty"`
	BaseURL         string            `json:"base_url,omitempty"`
	ContinuationID  string            `json:"continuation_id,omitempty"`
	Answers         []string          `json:"answers,omitempty"`
}

// ProgressSink receives typed, best-effort progress updates. A nil sink is
// valid. Sink calls are synchronous and should return quickly.
type ProgressSink func(plans.Progress)

// OperationPage is a bounded slice of the concrete operations in a plan.
type OperationPage struct {
	Operations []plans.Operation `json:"operations"`
	NextCursor int               `json:"next_cursor"`
	Total      int               `json:"total"`
}

// ConfigDocument preserves the exact user-edited text and a revision digest.
type ConfigDocument struct {
	Path     string   `json:"path"`
	Text     string   `json:"text"`
	Revision string   `json:"revision"`
	Warnings []string `json:"warnings,omitempty"`
}

// Service is the shared organization use-case boundary.
type Service struct {
	options     Options
	tx          *transactions.Store
	mu          sync.Mutex
	plans       map[string]storedPlan
	pending     map[string]continuation
	cacheMu     sync.Mutex
	cacheLoaded bool
	hashCache   *hash.HashCache
	// hashContent is the full-file hashing seam used by duplicate planning.
	// Transaction validation always hashes independently before mutation.
	hashContent func(context.Context, string) (plans.Fingerprint, error)
}

// New creates a service with explicitly configured storage and model access.
func New(options Options) *Service { return newService(options) }

func (s *Service) Plan(ctx context.Context, request Request, sink ProgressSink) (plans.Plan, error) {
	return s.plan(ctx, request, sink)
}

func (s *Service) GetPlan(id string) (plans.Plan, error) { return s.getPlan(id) }

func (s *Service) Operations(id string, cursor, limit int) (OperationPage, error) {
	return s.operations(id, cursor, limit)
}

func (s *Service) Validate(ctx context.Context, id string, selected []string) ([]plans.Operation, error) {
	return s.validate(ctx, id, selected)
}
