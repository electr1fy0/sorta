package cmd

import (
	"github.com/electr1fy0/sorta/internal/llm"
	"github.com/electr1fy0/sorta/internal/service"
	"github.com/spf13/cobra"
)

var (
	goalModel     string
	goalMaxSteps  int
	goalNames     []string
	goalNamesFile string
)

var goalCmd = &cobra.Command{
	Use:   "agent <directory> <instruction>",
	Short: "Plan and execute a natural language file-organization goal",
	Aliases: []string{
		"goal",
	},
	Args: cobra.ExactArgs(2),
	RunE: func(cmd *cobra.Command, args []string) error {
		dir, err := validateDir(args[0])
		if err != nil {
			return err
		}

		names, err := loadAgentNames(goalNames, goalNamesFile)
		if err != nil {
			return err
		}

		return runOrganization(service.Request{Root: dir, Mode: "goal", Instruction: args[1], Model: goalModel, Hints: names}, goalMaxSteps)
	},
}

func init() {
	goalCmd.Flags().StringVar(&goalModel, "model", llm.DefaultModel, "Planner model to use")
	goalCmd.Flags().IntVar(&goalMaxSteps, "max-steps", 8, "Maximum number of planner tool-call rounds")
	goalCmd.Flags().StringSliceVar(&goalNames, "names", nil, "Extra labels or hints to send to the planner")
	goalCmd.Flags().StringVar(&goalNamesFile, "names-file", "", "File containing one extra planner hint per line")
	rootCmd.AddCommand(goalCmd)
}
