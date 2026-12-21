package cmd

import (
	"github.com/electr1fy0/sorta/internal/plans"
	"github.com/electr1fy0/sorta/internal/service"
	"github.com/spf13/cobra"
)

func init() {
	apply := &cobra.Command{
		Use:   "apply <directory> --confirm <review_token>",
		Short: "Recheck a preview and apply all its changes only if it still matches",
		Args:  machineArgs(1),
		RunE: machineJSON(func(cmd *cobra.Command, args []string) (any, error) {
			req, err := machinePreviewRequest(cmd, args)
			if err != nil {
				return nil, err
			}
			token, _ := cmd.Flags().GetString("confirm")
			if token == "" {
				return nil, &plans.Error{Code: "confirmation_required", Message: "Run machine preview first and pass its review_token with --confirm."}
			}
			svc, err := organizationService()
			if err != nil {
				return nil, err
			}
			plan, err := svc.Plan(cmd.Context(), req, nil)
			if err != nil {
				return nil, err
			}
			return applyReviewed(cmd, svc, plan, token)
		}),
	}
	addMachinePreviewFlags(apply)
	apply.Flags().String("confirm", "", "review_token from machine preview with the same options")
	undo := &cobra.Command{
		Use:   "undo <directory> <transaction-id>",
		Short: "Preview an undo, or apply it with --confirm <review_token>",
		Args:  machineArgs(2), SilenceErrors: true, SilenceUsage: true,
		RunE: machineJSON(func(cmd *cobra.Command, args []string) (any, error) {
			if args[1] == "" {
				return nil, &plans.Error{Code: "transaction_required", Message: "Pass the transaction ID from machine history."}
			}
			svc, err := organizationService()
			if err != nil {
				return nil, err
			}
			plan, err := svc.PlanUndo(cmd.Context(), args[0], args[1])
			if err != nil {
				return nil, err
			}
			if !cmd.Flags().Changed("confirm") {
				return struct {
					plans.Plan
					ReviewToken string `json:"review_token"`
				}{plan, reviewToken(plan)}, nil
			}
			token, _ := cmd.Flags().GetString("confirm")
			return applyReviewed(cmd, svc, plan, token)
		}),
	}
	undo.Flags().String("confirm", "", "review_token from the undo preview")
	machineCmd.AddCommand(apply, undo)
}

func applyReviewed(cmd *cobra.Command, svc *service.Service, plan plans.Plan, token string) (any, error) {
	if dryRun {
		return nil, &plans.Error{Code: "dry_run", Message: "Use machine preview or omit --confirm on undo for a read-only preview."}
	}
	if token != reviewToken(plan) {
		return nil, &plans.Error{Code: "preview_mismatch", Message: "The preview changed or the token is incorrect. Review a new preview."}
	}
	if len(plan.Operations) == 0 {
		return nil, &plans.Error{Code: "no_changes", Message: "There are no changes to apply."}
	}
	ids := make([]string, len(plan.Operations))
	for i, op := range plan.Operations {
		ids[i] = op.ID
	}
	key, err := requestKey()
	if err != nil {
		return nil, err
	}
	return svc.Apply(cmd.Context(), plan.ID, ids, key, nil)
}
