package cmd

import (
	"bufio"
	"context"
	"crypto/rand"
	"encoding/hex"
	"fmt"
	"os"
	"os/signal"
	"path/filepath"
	"strings"
	"syscall"

	"github.com/electr1fy0/sorta/internal/core"
	"github.com/electr1fy0/sorta/internal/ops"
	"github.com/electr1fy0/sorta/internal/plans"
	"github.com/electr1fy0/sorta/internal/service"
)

func organizationService() (*service.Service, error) {
	data, err := core.GetSortaDir()
	if err != nil {
		return nil, err
	}
	return service.New(service.Options{DataDir: data, CacheDir: filepath.Join(data, "cache"), GlobalConfigPath: filepath.Join(data, "config")}), nil
}

// runOrganization is the terminal adapter for the same reviewed plans used by
// the native app. Terminal choices never cause the engine to re-plan at apply.
func runOrganization(request service.Request, maxRounds int) error {
	svc, err := organizationService()
	if err != nil {
		return err
	}
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	request.RecurseLevel = ops.RecurseLevel
	request.RecurseLevelSet = true
	request.APIKey = os.Getenv("GROQ_API_KEY")
	request.BaseURL = os.Getenv("GROQ_BASE_URL")
	if maxRounds < 1 {
		maxRounds = 1
	}
	var plan plans.Plan
	for round := 0; round < maxRounds; round++ {
		plan, err = svc.Plan(ctx, request, nil)
		if err != nil {
			return err
		}
		if len(plan.Questions) == 0 {
			break
		}
		if dryRun {
			for _, question := range plan.Questions {
				fmt.Println(question)
			}
			fmt.Println("Clarification required before a concrete preview can be produced.")
			return nil
		}
		answers, err := collectAgentNames(plan.Questions)
		if err != nil {
			return err
		}
		request.ContinuationID = plan.ContinuationID
		request.Answers = answers
	}
	if len(plan.Questions) > 0 {
		return fmt.Errorf("planner hit max clarification rounds (%d)", maxRounds)
	}
	if len(plan.Operations) == 0 {
		fmt.Println("No operations needed.")
		return nil
	}
	fmt.Printf("Dir: %s\n%s\n", plan.Root, plan.Summary)
	for _, warning := range plan.Warnings {
		fmt.Printf("Warning: %s\n", warning)
	}
	for _, op := range plan.Operations {
		if op.Kind == "mkdir" {
			fmt.Printf("  create directory %s\n", op.Destination)
		} else {
			fmt.Printf("  %s %s -> %s\n", op.Kind, op.Source, op.Destination)
		}
	}
	if dryRun {
		fmt.Println("Dry run complete. No changes made.")
		return nil
	}
	selected := make([]string, 0, len(plan.Operations))
	if isTerminalFunc() {
		var rows []core.FileOperation
		ids := make(map[string]string)
		for _, op := range plan.Operations {
			if op.Kind == "mkdir" {
				continue
			}
			kind := core.OpMove
			if op.Kind == "rename" {
				kind = core.OpRename
			}
			if op.Kind == "dedupe" {
				kind = core.OpDedupe
			}
			source := filepath.Join(plan.Root, filepath.FromSlash(op.Source))
			dest := filepath.Join(plan.Root, filepath.FromSlash(op.Destination))
			rows = append(rows, core.FileOperation{OpType: kind, File: core.FileEntry{RootDir: plan.Root, SourcePath: source, Size: op.Size}, DestPath: dest, Size: op.Size})
			ids[source+"\x00"+dest] = op.ID
		}
		if len(rows) == 0 {
			for _, op := range plan.Operations {
				selected = append(selected, op.ID)
			}
		} else {
			chosen, err := selectOperations(plan.Root, rows)
			if err != nil {
				fmt.Println("Operation cancelled.")
				return nil
			}
			for _, op := range chosen {
				if id := ids[op.File.SourcePath+"\x00"+op.DestPath]; id != "" {
					selected = append(selected, id)
				}
			}
			selected = withDependencies(plan, selected)
		}
	} else {
		fmt.Print("Do you want to execute this plan? [y/N]: ")
		answer, _ := bufio.NewReader(cmdStdin).ReadString('\n')
		if normalized := strings.ToLower(strings.TrimSpace(answer)); normalized != "y" && normalized != "yes" {
			fmt.Println("Operation cancelled.")
			return nil
		}
		for _, op := range plan.Operations {
			selected = append(selected, op.ID)
		}
	}
	if len(selected) == 0 {
		fmt.Println("No operations selected.")
		return nil
	}
	key, err := requestKey()
	if err != nil {
		return err
	}
	record, err := svc.Apply(ctx, plan.ID, selected, key, nil)
	if err != nil {
		return err
	}
	if record.Status != "committed" {
		return fmt.Errorf("transaction %s ended in %s; inspect recovery before retrying", record.ID, record.Status)
	}
	legacy := core.Transaction{ID: record.ID, TType: core.TAction}
	for _, op := range record.Operations {
		if op.Kind == "mkdir" {
			continue
		}
		kind := core.OpMove
		if op.Kind == "rename" {
			kind = core.OpRename
		}
		if op.Kind == "dedupe" {
			kind = core.OpDedupe
		}
		legacy.Operations = append(legacy.Operations, core.FileOperation{OpType: kind, File: core.FileEntry{RootDir: record.Root, SourcePath: filepath.Join(record.Root, filepath.FromSlash(op.Source)), Size: op.Size}, DestPath: filepath.Join(record.Root, filepath.FromSlash(op.Destination)), Size: op.Size})
	}
	if len(legacy.Operations) > 0 {
		if err := ops.LogToHistory(legacy); err != nil {
			fmt.Fprintf(os.Stderr, "Warning: transaction committed but legacy history indexing failed: %v\n", err)
		}
	}
	fmt.Printf("Committed transaction %s (%d reviewed operations).\n", record.ID, len(record.Operations))
	return nil
}

func withDependencies(plan plans.Plan, selected []string) []string {
	byID := make(map[string]plans.Operation, len(plan.Operations))
	for _, op := range plan.Operations {
		byID[op.ID] = op
	}
	seen := make(map[string]bool)
	var visit func(string)
	visit = func(id string) {
		if seen[id] {
			return
		}
		seen[id] = true
		for _, dep := range byID[id].DependsOn {
			visit(dep)
		}
	}
	for _, id := range selected {
		visit(id)
	}
	out := make([]string, 0, len(seen))
	for _, op := range plan.Operations {
		if seen[op.ID] {
			out = append(out, op.ID)
		}
	}
	return out
}

func requestKey() (string, error) {
	var key [16]byte
	_, err := rand.Read(key[:])
	return hex.EncodeToString(key[:]), err
}
