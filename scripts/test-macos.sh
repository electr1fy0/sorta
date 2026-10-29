#!/bin/bash
set -euo pipefail
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo_root"
go vet ./...
go test -race ./... -count=1
mkdir -p dist/macos
go build -o dist/macos/sorta-engine ./engine
SORTA_TEST_ENGINE="$repo_root/dist/macos/sorta-engine" ./scripts/test-swift.sh
./scripts/build-macos.sh
python3 scripts/test-engine.py --engine dist/macos/Sorta.app/Contents/Helpers/sorta-engine
dist/macos/Sorta.app/Contents/MacOS/Sorta --smoke-test
