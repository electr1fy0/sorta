package cmd

import (
	"github.com/electr1fy0/sorta/internal/dupl"
	"github.com/electr1fy0/sorta/internal/ops"
	"github.com/electr1fy0/sorta/internal/service"
	"github.com/spf13/cobra"
)

var duplCmd = &cobra.Command{
	Use:     "duplicates <directory>",
	Short:   "Filter out duplicate files",
	Args:    cobra.MaximumNArgs(1),
	Aliases: []string{"dupl", "dedupe", "dd"},

	RunE: func(cmd *cobra.Command, args []string) error {
		dir, err := getDir(args)
		if err != nil {
			return err
		}

		if ops.DuplNuke {
			return runSort(dir, dupl.NewDuplicateFinder(), nil)
		}
		return runOrganization(service.Request{Root: dir, Mode: "duplicates"}, 1)
	},
}

func init() {
	duplCmd.PersistentFlags().BoolVar(&ops.DuplNuke, "nuke", false, "Delete duplicates permanently")
	rootCmd.AddCommand(duplCmd)
}
