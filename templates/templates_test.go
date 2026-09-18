package templates

import (
	"strings"
	"testing"

	"gopkg.in/yaml.v3"
)

func TestTemplates(t *testing.T) {
	if len(strings.TrimSpace(DefaultPrompt)) == 0 {
		t.Error("expected DefaultPrompt to be non-empty")
	}

	if len(strings.TrimSpace(DefaultConfig)) == 0 {
		t.Error("expected DefaultConfig to be non-empty")
	}

	var m map[string]any
	if err := yaml.Unmarshal([]byte(DefaultConfig), &m); err != nil {
		t.Errorf("DefaultConfig is not valid YAML: %v", err)
	}
}
