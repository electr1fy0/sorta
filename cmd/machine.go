package cmd

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"os/signal"
	"strings"
	"syscall"

	"github.com/electr1fy0/sorta/internal/config"
	"github.com/electr1fy0/sorta/internal/plans"
	"github.com/electr1fy0/sorta/internal/protocol"
	"github.com/electr1fy0/sorta/internal/rename"
	"github.com/electr1fy0/sorta/internal/service"
	"github.com/spf13/cobra"
)

var errMachineReported = errors.New("machine command failed")

var machineCmd = &cobra.Command{
	Use:   "machine",
	Short: "JSON commands and a persistent protocol for automation",
	Args:  machineArgs(0),
	RunE: func(cmd *cobra.Command, args []string) error {
		return cmd.Help()
	},
	PersistentPreRunE: func(cmd *cobra.Command, args []string) error {
		if dryRun && (cmd.Name() == "serve" || cmd.Name() == "apply") {
			return &plans.Error{Code: "dry_run_conflict", Message: "--dry-run cannot be used with this command"}
		}
		return nil
	},
}

var machineServeCmd = &cobra.Command{
	Use:   "serve",
	Short: "Serve protocol v1 as newline-delimited JSON on stdin and stdout",
	Args:  machineArgs(0),
	RunE: func(cmd *cobra.Command, args []string) error {
		if cmd.Flags().Changed("config-path") || cmd.Flags().Changed("recurse-level") {
			return &plans.Error{Code: "invalid_request", Message: "Pass config_path and recurse_level in plan requests when serving"}
		}
		svc, err := organizationService()
		if err != nil {
			return err
		}
		ctx, stop := machineSignalContext(cmd.Context())
		defer stop()
		server := protocol.Server{Handler: protocol.ServiceHandler(svc), Build: Version}
		return server.Serve(ctx, cmd.InOrStdin(), cmd.OutOrStdout())
	},
}

var machinePreviewCmd = &cobra.Command{
	Use:   "preview <directory>",
	Short: "Preview a deterministic plan without changing files",
	Args:  machineArgs(1),
	RunE: machineJSON(func(cmd *cobra.Command, args []string) (any, error) {
		request, err := machinePreviewRequest(cmd, args)
		if err != nil {
			return nil, err
		}
		svc, err := organizationService()
		if err != nil {
			return nil, err
		}
		plan, err := svc.Plan(cmd.Context(), request, nil)
		if err != nil {
			return nil, err
		}
		return struct {
			plans.Plan
			ReviewToken string `json:"review_token"`
		}{Plan: plan, ReviewToken: reviewToken(plan)}, nil
	}),
}

var machineHistoryCmd = &cobra.Command{
	Use:   "history <directory>",
	Short: "Read a page of transaction history",
	Args:  machineArgs(1),
	RunE: machineJSON(func(cmd *cobra.Command, args []string) (any, error) {
		root, err := validateDir(args[0])
		if err != nil {
			return nil, machineInvalid(err.Error())
		}
		cursor, err := cmd.Flags().GetInt("cursor")
		if err != nil {
			return nil, err
		}
		limit, err := cmd.Flags().GetInt("limit")
		if err != nil {
			return nil, err
		}
		if cursor < 0 || limit < 1 || limit > 25 {
			return nil, machineInvalid("cursor must be nonnegative and limit must be between 1 and 25")
		}
		svc, err := organizationService()
		if err != nil {
			return nil, err
		}
		params, err := json.Marshal(struct {
			Root   string `json:"root"`
			Cursor int    `json:"cursor"`
			Limit  int    `json:"limit"`
		}{root, cursor, limit})
		if err != nil {
			return nil, err
		}
		return protocol.ServiceHandler(svc)(cmd.Context(), "history", params, nil)
	}),
}

var machineRulesCmd = &cobra.Command{
	Use:   "rules <directory>",
	Short: "Inspect the effective rules and ignore patterns",
	Args:  machineArgs(1),
	RunE: machineJSON(func(cmd *cobra.Command, args []string) (any, error) {
		root, err := validateDir(args[0])
		if err != nil {
			return nil, machineInvalid(err.Error())
		}
		path, err := machineConfigPath(cmd)
		if err != nil {
			return nil, err
		}
		svc, err := organizationService()
		if err != nil {
			return nil, err
		}
		doc, err := svc.Config(cmd.Context(), root, path)
		if err != nil {
			return nil, err
		}
		parsed, err := config.ParseText(doc.Text)
		if err != nil {
			return nil, err
		}
		type matcher struct {
			Type   string `json:"type"`
			Raw    string `json:"raw"`
			Negate bool   `json:"negate"`
		}
		type rule struct {
			Folder   string    `json:"folder"`
			Priority int       `json:"priority"`
			MatchAll bool      `json:"match_all"`
			Matchers []matcher `json:"matchers"`
		}
		rules := make([]rule, 0, len(parsed.Rules))
		for _, r := range parsed.Rules {
			item := rule{Folder: r.Folder, Priority: r.Priority, MatchAll: r.MatchAll, Matchers: make([]matcher, 0, len(r.Matchers))}
			for _, m := range r.Matchers {
				var kind string
				switch m.Type {
				case config.MatcherKeyword:
					kind = "keyword"
				case config.MatcherExtension:
					kind = "extension"
				case config.MatcherRegex:
					kind = "regex"
				case config.MatcherCatchAll:
					kind = "catch_all"
				}
				item.Matchers = append(item.Matchers, matcher{Type: kind, Raw: m.Raw, Negate: m.Negate})
			}
			rules = append(rules, item)
		}
		return struct {
			Config service.ConfigDocument `json:"config"`
			Rules  []rule                 `json:"rules"`
			Ignore []string               `json:"ignore"`
		}{doc, rules, append([]string{}, parsed.Blacklist...)}, nil
	}),
}

func machineJSON(run func(*cobra.Command, []string) (any, error)) func(*cobra.Command, []string) error {
	return func(cmd *cobra.Command, args []string) error {
		parent := cmd.Context()
		ctx, stop := machineSignalContext(parent)
		defer stop()
		cmd.SetContext(ctx)
		defer cmd.SetContext(parent)
		result, err := run(cmd, args)
		if err != nil {
			return err
		}
		return json.NewEncoder(cmd.OutOrStdout()).Encode(protocol.Response{
			ProtocolVersion: protocol.Version, RequestID: "cli", Seq: 1, Event: "completed", Result: result,
		})
	}
}

func machineSignalContext(parent context.Context) (context.Context, context.CancelFunc) {
	if parent == nil {
		parent = context.Background()
	}
	return signal.NotifyContext(parent, os.Interrupt, syscall.SIGTERM)
}

func machineInvalid(message string) error {
	return &plans.Error{Code: "invalid_request", Message: message}
}

func machineArgs(count int) cobra.PositionalArgs {
	return func(cmd *cobra.Command, args []string) error {
		if err := cobra.ExactArgs(count)(cmd, args); err != nil {
			return machineInvalid(err.Error())
		}
		return nil
	}
}

func configureMachineCommand(cmd *cobra.Command) {
	cmd.SilenceErrors = true
	cmd.SilenceUsage = true
}

func isMachineCommand(cmd *cobra.Command) bool {
	for cmd != nil {
		if cmd == machineCmd {
			return true
		}
		cmd = cmd.Parent()
	}
	return false
}

// IsMachineInvocation reports whether the arguments select the machine CLI.
// Machine clients supply their environment explicitly and do not load .env files.
func IsMachineInvocation(args []string) bool {
	cmd, _, _ := rootCmd.Find(args)
	return isMachineCommand(cmd)
}

func writeMachineFailure(cmd *cobra.Command, err error) error {
	pe := &plans.Error{Code: "command_error", Message: err.Error()}
	var typed *plans.Error
	if errors.As(err, &typed) {
		copy := *typed
		pe = &copy
	} else if errors.Is(err, context.Canceled) {
		pe = &plans.Error{Code: "cancelled", Message: "Operation cancelled"}
	} else if errors.Is(err, context.DeadlineExceeded) {
		pe = &plans.Error{Code: "timeout", Message: "Operation timed out"}
	}
	return json.NewEncoder(cmd.OutOrStdout()).Encode(protocol.Response{
		ProtocolVersion: protocol.Version, RequestID: "cli", Seq: 1, Event: "failed", Error: pe,
	})
}

func addMachinePreviewFlags(cmd *cobra.Command) {
	configureMachineCommand(cmd)
	cmd.Flags().String("mode", "rules", "Planning mode: rules, rename, or duplicates")
	cmd.Flags().String("case", "", "Filename case for rename: snake, kebab, camel, pascal, upper, lower, or title")
	cmd.Flags().String("config-text", "", "YAML configuration text to use instead of a config file")
}

func machineConfigPath(cmd *cobra.Command) (string, error) {
	path, err := cmd.Flags().GetString("config-path")
	if err != nil || path == "" {
		return path, err
	}
	path, err = resolvePath(path)
	if err != nil {
		return "", machineInvalid(err.Error())
	}
	return path, nil
}

func machinePreviewRequest(cmd *cobra.Command, args []string) (service.Request, error) {
	if len(args) != 1 {
		return service.Request{}, machineInvalid("A single directory is required")
	}
	root, err := validateDir(args[0])
	if err != nil {
		return service.Request{}, machineInvalid(err.Error())
	}
	mode, err := cmd.Flags().GetString("mode")
	if err != nil {
		return service.Request{}, err
	}
	if mode != "rules" && mode != "rename" && mode != "duplicates" {
		return service.Request{}, machineInvalid("mode must be rules, rename, or duplicates")
	}
	caseName, err := cmd.Flags().GetString("case")
	if err != nil {
		return service.Request{}, err
	}
	if mode == "rename" {
		caseType, err := rename.ParseCaseType(caseName)
		if err != nil || caseType == rename.CaseNone {
			return service.Request{}, machineInvalid("rename requires --case snake, kebab, camel, pascal, upper, lower, or title")
		}
		caseName = caseType.String()
	} else if strings.TrimSpace(caseName) != "" {
		return service.Request{}, machineInvalid("--case is only available for rename")
	}
	text, err := cmd.Flags().GetString("config-text")
	if err != nil {
		return service.Request{}, err
	}
	path, err := machineConfigPath(cmd)
	if err != nil {
		return service.Request{}, err
	}
	if text != "" && path != "" {
		return service.Request{}, machineInvalid("--config-text and --config-path cannot be combined")
	}
	recurse, err := cmd.Flags().GetInt("recurse-level")
	if err != nil {
		return service.Request{}, err
	}
	if recurse < 0 {
		return service.Request{}, machineInvalid("recurse-level cannot be negative")
	}
	return service.Request{Root: root, Mode: mode, Case: caseName, ConfigPath: path, ConfigText: text, RecurseLevel: recurse, RecurseLevelSet: true}, nil
}

func init() {
	configureMachineCommand(machineCmd)
	configureMachineCommand(machineServeCmd)
	configureMachineCommand(machineHistoryCmd)
	configureMachineCommand(machineRulesCmd)
	machineCmd.SetFlagErrorFunc(func(cmd *cobra.Command, err error) error {
		return machineInvalid(err.Error())
	})
	addMachinePreviewFlags(machinePreviewCmd)
	machineHistoryCmd.Flags().Int("cursor", 0, "Offset of the first transaction")
	machineHistoryCmd.Flags().Int("limit", 25, "Maximum number of transactions (1-25)")
	machineCmd.AddCommand(machineServeCmd, machinePreviewCmd, machineHistoryCmd, machineRulesCmd)
	rootCmd.AddCommand(machineCmd)
}
