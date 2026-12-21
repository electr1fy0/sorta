package cmd

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"time"

	"github.com/creativeprojects/go-selfupdate"
	"github.com/mattn/go-isatty"
	"github.com/spf13/cobra"
)

var (
	runUpdateSelf = func(ctx context.Context, currentVersion string) (string, error) {
		repo := selfupdate.ParseSlug("electr1fy0/sorta")
		latest, err := selfupdate.UpdateSelf(ctx, currentVersion, repo)
		if err != nil {
			return "", err
		}
		return latest.Version(), nil
	}
	runDetectLatest = func(ctx context.Context, currentVersion string) (latestVersion string, isGreater bool, err error) {
		repo := selfupdate.ParseSlug("electr1fy0/sorta")
		latest, found, err := selfupdate.DetectLatest(ctx, repo)
		if err != nil || !found {
			return "", false, err
		}
		return latest.Version(), latest.GreaterThan(currentVersion), nil
	}
	isTerminalFunc = func() bool {
		return isatty.IsTerminal(os.Stdout.Fd()) || isatty.IsCygwinTerminal(os.Stdout.Fd())
	}
)

var updateCmd = &cobra.Command{
	Use:   "update",
	Short: "Update sorta to the latest version",
	RunE: func(cmd *cobra.Command, args []string) error {
		if executable, err := os.Executable(); err == nil && filepath.Base(filepath.Dir(executable)) == "Helpers" && filepath.Base(filepath.Dir(filepath.Dir(executable))) == "Contents" {
			return fmt.Errorf("update Sorta.app to update its bundled command line tool")
		}
		latestVersion, err := runUpdateSelf(context.Background(), Version)

		if err != nil {
			return fmt.Errorf("update failed: %w", err)
		}

		if latestVersion == Version {
			fmt.Printf("sorta is already up to date (version %s)\n", Version)
		} else {
			fmt.Printf("Successfully updated sorta to version %s\n", latestVersion)
		}
		return nil
	},
}

func init() {
	rootCmd.AddCommand(updateCmd)
}

// CheckForUpdates checks if a newer version of sorta has been released.
func CheckForUpdates() {
	if !isTerminalFunc() {
		return
	}

	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()

	latestVersion, isGreater, err := runDetectLatest(ctx, Version)
	if err != nil || !isGreater {
		return
	}

	fmt.Printf("\n--- A new version of sorta is available: %s ---\n", latestVersion)
	fmt.Printf("Run 'sorta update' to install it.\n\n")
}
