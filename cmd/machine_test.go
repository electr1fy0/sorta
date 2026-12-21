package cmd

import (
	"bytes"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/electr1fy0/sorta/internal/protocol"
	"github.com/spf13/cobra"
	"github.com/spf13/pflag"
)

func resetMachineTestFlags() {
	ResetFlags()
	reset := func(flags *pflag.FlagSet) {
		flags.VisitAll(func(flag *pflag.Flag) {
			_ = flag.Value.Set(flag.DefValue)
			flag.Changed = false
		})
	}
	reset(rootCmd.PersistentFlags())
	var visit func(*cobra.Command)
	visit = func(cmd *cobra.Command) {
		reset(cmd.Flags())
		reset(cmd.PersistentFlags())
		for _, child := range cmd.Commands() {
			visit(child)
		}
	}
	visit(machineCmd)
}

func machineCall(t *testing.T, input string, args ...string) (protocol.Response, error) {
	t.Helper()
	resetMachineTestFlags()
	var out, stderr bytes.Buffer
	rootCmd.SetOut(&out)
	rootCmd.SetErr(&stderr)
	rootCmd.SetIn(strings.NewReader(input))
	rootCmd.SetArgs(append([]string{"machine"}, args...))
	defer func() {
		resetMachineTestFlags()
		rootCmd.SetOut(nil)
		rootCmd.SetErr(nil)
		rootCmd.SetIn(nil)
	}()
	err := executeCommand()
	if stderr.Len() != 0 {
		t.Fatalf("unexpected stderr: %s", stderr.String())
	}
	var response protocol.Response
	if decodeErr := json.Unmarshal(out.Bytes(), &response); decodeErr != nil {
		t.Fatalf("invalid response %q: %v (command error %v)", out.String(), decodeErr, err)
	}
	if response.ProtocolVersion != protocol.Version {
		t.Fatalf("bad version: %+v", response)
	}
	return response, err
}

func machineFixture(t *testing.T) string {
	t.Helper()
	base := t.TempDir()
	t.Setenv("SORTA_DIR", filepath.Join(base, "state"))
	root := filepath.Join(base, "root with spaces")
	if err := os.Mkdir(root, 0755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(root, "Hello World.txt"), []byte("content"), 0644); err != nil {
		t.Fatal(err)
	}
	return root
}

func TestMachinePreviewAndRules(t *testing.T) {
	root := machineFixture(t)
	rules := "rules:\n  - folder: Documents\n    keywords: [.txt]\nignore: [ignored]\n"
	response, err := machineCall(t, "", "preview", root, "--config-text", rules)
	if err != nil || response.Event != "completed" {
		t.Fatalf("preview: %+v, %v", response, err)
	}
	result := response.Result.(map[string]any)
	if result["review_token"] == "" || result["operation_count"] != nil {
		t.Fatalf("unexpected preview: %+v", result)
	}
	operations := result["operations"].([]any)
	if len(operations) != 2 {
		t.Fatalf("expected mkdir and move: %+v", operations)
	}
	if _, err := os.Stat(filepath.Join(root, ".sorta")); !os.IsNotExist(err) {
		t.Fatalf("preview created transaction metadata: %v", err)
	}
	if _, err := os.Stat(filepath.Join(root, "Hello World.txt")); err != nil {
		t.Fatal(err)
	}
	configPath := filepath.Join(t.TempDir(), "config.yaml")
	if err := os.WriteFile(configPath, []byte(rules), 0644); err != nil {
		t.Fatal(err)
	}
	response, err = machineCall(t, "", "rules", root, "--config-path", configPath)
	if err != nil || response.Event != "completed" {
		t.Fatalf("rules: %+v, %v", response, err)
	}
	result = response.Result.(map[string]any)
	if len(result["rules"].([]any)) != 1 || len(result["ignore"].([]any)) != 1 {
		t.Fatalf("unexpected rules: %+v", result)
	}
	response, err = machineCall(t, "", "history", root)
	if err != nil || response.Event != "completed" || response.Result.(map[string]any)["total"] != float64(0) {
		t.Fatalf("history: %+v, %v", response, err)
	}
}

func TestMachineRenamePreviewIsDeterministic(t *testing.T) {
	root := machineFixture(t)
	var token string
	for i := 0; i < 2; i++ {
		response, err := machineCall(t, "", "preview", root, "--mode", "rename", "--case", "snake")
		if err != nil || response.Event != "completed" {
			t.Fatalf("rename preview: %+v, %v", response, err)
		}
		result := response.Result.(map[string]any)
		next := result["review_token"].(string)
		if token != "" && next != token {
			t.Fatal("review token changed for the same preview")
		}
		token = next
	}
}

func TestMachineRejectsInvalidInput(t *testing.T) {
	root := machineFixture(t)
	cases := [][]string{
		{"unknown"},
		{"preview"},
		{"preview", root, "--mode", "goal"},
		{"preview", root, "--mode", "ai_rename"},
		{"preview", root, "--mode", "rename"},
		{"preview", root, "--mode", "rename", "--case", "none"},
		{"preview", root, "--case", "snake"},
		{"preview", root, "--recurse-level", "-1"},
		{"preview", root, "--config-text", "rules: []", "--config-path", "anything"},
		{"preview", root, "--unknown"},
		{"history", root, "--limit", "0"},
		{"history", root, "--cursor", "-1"},
		{"serve", "--config-path", "anything"},
		{"serve", "--recurse-level", "1"},
		{"serve", "--dry-run"},
		{"apply", root, "--dry-run"},
	}
	for _, args := range cases {
		t.Run(strings.Join(args, " "), func(t *testing.T) {
			response, err := machineCall(t, "", args...)
			if !errors.Is(err, errMachineReported) || response.Event != "failed" || response.Error == nil || response.Error.Code == "" {
				t.Fatalf("expected structured failure: %+v, %v", response, err)
			}
		})
	}
	if _, err := os.Stat(filepath.Join(root, "Hello World.txt")); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(root, ".sorta")); !os.IsNotExist(err) {
		t.Fatalf("invalid requests mutated root: %v", err)
	}
}

func TestMachineServeHandshake(t *testing.T) {
	resetMachineTestFlags()
	var out, stderr bytes.Buffer
	rootCmd.SetOut(&out)
	rootCmd.SetErr(&stderr)
	rootCmd.SetIn(strings.NewReader(
		"{\"protocol_version\":1,\"request_id\":\"hello\",\"method\":\"hello\",\"params\":{}}\n" +
			"{\"protocol_version\":1,\"request_id\":\"stop\",\"method\":\"shutdown\",\"params\":{}}\n"))
	rootCmd.SetArgs([]string{"machine", "serve"})
	defer func() {
		resetMachineTestFlags()
		rootCmd.SetOut(nil)
		rootCmd.SetErr(nil)
		rootCmd.SetIn(nil)
	}()
	if err := executeCommand(); err != nil || stderr.Len() != 0 {
		t.Fatalf("serve: %v, stderr %q", err, stderr.String())
	}
	lines := strings.Split(strings.TrimSpace(out.String()), "\n")
	if len(lines) != 2 {
		t.Fatalf("unexpected frames: %q", out.String())
	}
	for _, line := range lines {
		var response protocol.Response
		if err := json.Unmarshal([]byte(line), &response); err != nil || response.Event != "completed" {
			t.Fatalf("invalid frame: %q, %v", line, err)
		}
	}
}

func TestMachineInvocationDetection(t *testing.T) {
	for _, args := range [][]string{
		{"machine", "preview", "."},
		{"--dry-run", "machine", "serve"},
		{"--config-path", "path", "machine", "rules", "."},
		{"machine", "unknown"},
	} {
		if !IsMachineInvocation(args) {
			t.Errorf("not detected: %v", args)
		}
	}
	if IsMachineInvocation([]string{"sort", "machine"}) {
		t.Error("legacy command misidentified")
	}
}
