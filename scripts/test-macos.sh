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
bundle="$repo_root/dist/macos/Sorta.app"
codesign --verify --deep --strict --verbose=2 "$bundle"
for helper in sorta-engine sorta; do
  codesign --verify --strict --verbose=2 "$bundle/Contents/Helpers/$helper"
done
python3 scripts/test-bundled-cli.py --bundle "$bundle"
python3 scripts/test-machine.py "$bundle/Contents/Helpers/sorta"
python3 scripts/test-engine.py --engine "$bundle/Contents/Helpers/sorta-engine"
"$bundle/Contents/MacOS/Sorta" --smoke-test
