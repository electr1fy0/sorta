package cmd

import (
	"errors"
	"fmt"
	"os"

	"github.com/electr1fy0/sorta/internal/ops"
	"github.com/spf13/cobra"
)

var (
	dryRun     bool
	configPath string
)

var osExit = os.Exit

var rootCmd = &cobra.Command{
	Use:   "sorta",
	Short: "CLI to sort files based on keywords and extensions",
	Long:  "A file organization tool that can sort by extension, config rules, or find duplicates.",
	PersistentPostRun: func(cmd *cobra.Command, args []string) {
		if cmd.Name() != "update" && cmd.Name() != "version" && !isMachineCommand(cmd) {
			CheckForUpdates()
		}
	},
}

// Execute executes the root command.
func Execute() {
	if err := executeCommand(); err != nil {
		if !errors.Is(err, errMachineReported) {
			fmt.Fprintf(os.Stderr, "Error: %v\n", err)
		}
		osExit(1)
	}
}

func executeCommand() error {
	cmd, err := rootCmd.ExecuteC()
	if err != nil && isMachineCommand(cmd) {
		if writeErr := writeMachineFailure(cmd, err); writeErr != nil {
			return fmt.Errorf("cannot write machine response: %w", writeErr)
		}
		return fmt.Errorf("%w: %v", errMachineReported, err)
	}
	return err
}

// ResetFlags resets CLI persistent flags to their defaults.
func ResetFlags() {
	dryRun = false
	configPath = ""
	ops.RecurseLevel = 1 << 10
	ops.DuplNuke = false
	rootCmd.SetArgs(nil)
}

// RootCmd returns the root cobra command (useful for testing).
func RootCmd() *cobra.Command {
	return rootCmd
}

func init() {
	rootCmd.PersistentFlags().BoolVar(&dryRun, "dry-run", false, "Do a dry run without making changes")
	rootCmd.PersistentFlags().StringVar(&configPath, "config-path", "", "Path to config file (default: ~/.sorta/config)")
	rootCmd.PersistentFlags().IntVar(&ops.RecurseLevel, "recurse-level", 1<<10, "Level of recursion to perform in the directory")
}
