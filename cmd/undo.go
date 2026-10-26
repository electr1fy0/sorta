package cmd

import (
	"bufio"
	"context"
	"errors"
	"fmt"
	"strings"

	"github.com/electr1fy0/sorta/internal/core"
	"github.com/electr1fy0/sorta/internal/ops"
	"github.com/spf13/cobra"
)

var undoCmd = &cobra.Command{
	Use:     "undo <directory>",
	Short:   "Undo the last operation on a directory",
	Aliases: []string{"u", "revert"},
	Args:    cobra.MaximumNArgs(1),
	RunE: func(cmd *cobra.Command, args []string) error {
		dir, err := getDir(args)
		if err != nil {
			return err
		}
		fmt.Printf("Are you sure you want to undo the last operation in %s? [y/N]: ", dir)
		reader := bufio.NewReader(cmdStdin)
		ans, _ := reader.ReadString('\n')
		if strings.ToLower(strings.TrimSpace(ans)) != "y" {
			fmt.Println("Undo cancelled.")
			return nil
		}

		svc, err := organizationService()
		if err != nil {
			return err
		}
		records, err := svc.History(context.Background(), dir)
		if err != nil {
			return err
		}
		if len(records) > 0 {
			undone := map[string]bool{}
			for _, record := range records {
				if record.Status == "committed" && record.UndoOf != "" {
					undone[record.UndoOf] = true
				}
			}
			for _, record := range records {
				if record.Status != "committed" || record.UndoOf != "" || undone[record.ID] {
					continue
				}
				plan, err := svc.PlanUndo(cmd.Context(), dir, record.ID)
				if err != nil {
					return err
				}
				selected := make([]string, 0, len(plan.Operations))
				for _, op := range plan.Operations {
					selected = append(selected, op.ID)
				}
				key, err := requestKey()
				if err != nil {
					return err
				}
				if _, err := svc.Apply(cmd.Context(), plan.ID, selected, key, nil); err != nil {
					return err
				}
				legacy := core.Transaction{ID: record.ID, TType: core.TUndo}
				for _, op := range record.Operations {
					if op.Source != "" {
						legacy.Operations = append(legacy.Operations, core.FileOperation{File: core.FileEntry{RootDir: record.Root}})
					}
				}
				if err := ops.LogToHistory(legacy); err != nil {
					fmt.Printf("Warning: undo committed but legacy history update failed: %v\n", err)
				}
				fmt.Printf("Undid last operation in: %s\n", dir)
				return nil
			}
			fmt.Printf("No recorded operations available to undo for %s\n", dir)
			return nil
		}
		if err := ops.Undo(dir); err != nil {
			if errors.Is(err, ops.ErrAlreadyUndone) {
				fmt.Printf("Last operation in %s already undone\n", dir)
				return nil
			}
			if errors.Is(err, ops.ErrNoHistory) {
				fmt.Printf("No recorded operations found for %s\n", dir)
				return nil
			}
			return err
		}

		fmt.Printf("Undid last operation in: %s\n", dir)
		return nil
	},
}

func init() {
	rootCmd.AddCommand(undoCmd)
}
