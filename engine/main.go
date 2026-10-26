// sorta-engine is the private, machine-readable helper bundled with Sorta.app.
package main

import (
	"context"
	"flag"
	"fmt"
	"os"
	"os/signal"
	"path/filepath"
	"syscall"

	"github.com/electr1fy0/sorta/internal/protocol"
	"github.com/electr1fy0/sorta/internal/service"
)

var version = "dev"

func main() {
	home, err := os.UserHomeDir()
	if err != nil {
		fmt.Fprintln(os.Stderr, "Cannot resolve the home directory")
		os.Exit(1)
	}
	dataDir := flag.String("data-dir", filepath.Join(home, "Library", "Application Support", "Sorta"), "Engine data directory")
	cacheDir := flag.String("cache-dir", filepath.Join(home, "Library", "Caches", "Sorta"), "Hash cache directory")
	globalConfig := flag.String("global-config", filepath.Join(home, ".sorta", "config"), "Legacy global rule configuration")
	flag.Parse()
	if flag.NArg() != 0 {
		fmt.Fprintln(os.Stderr, "This helper accepts protocol messages on stdin")
		os.Exit(2)
	}
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	svc := service.New(service.Options{DataDir: *dataDir, CacheDir: *cacheDir, GlobalConfigPath: *globalConfig})
	server := protocol.Server{Handler: protocol.ServiceHandler(svc), Build: version}
	if err := server.Serve(ctx, os.Stdin, os.Stdout); err != nil && ctx.Err() == nil {
		fmt.Fprintln(os.Stderr, "Engine transport closed unexpectedly")
		os.Exit(1)
	}
}
