# Native macOS development

Sorta's desktop app is a SwiftUI/AppKit executable backed by a bundled Go
helper. It contains no web runtime, local HTTP server, or JavaScript UI.

## Build and launch

Requirements: macOS 14+, a Go version satisfying `go.mod`, and selected Apple
developer tools with Swift 6 and the macOS SDK. Full Xcode is supported; the
build also works with the Command Line Tools used during development.

The scripts use SwiftPM's native build backend. When selected Command Line
Tools lack SwiftUIMacros with a macOS 27 or newer SDK, they automatically use
the installed macOS 26 SDK if available. Set `SDKROOT` to explicitly select an
SDK. Full Xcode and older Command Line Tools use their selected SDK by default.

```sh
./scripts/build-macos.sh
open dist/macos/Sorta.app
```

The build script compiles both executables from this checkout, embeds the
helper in `Contents/Helpers`, and verifies their signatures. Local builds use
ad-hoc signing. They are development artifacts, not notarized public releases.

Use `CONFIGURATION=debug` for a debug app. `APP_VERSION=0.1.0` and
`APP_BUILD_NUMBER=1` override bundle metadata. A release build ignores the
debug-only `SORTA_ENGINE_PATH` override and uses its bundled helper directly.

Open `macos/Package.swift` in Xcode to work on the native source. The package
contains the `SortaKit` library, `SortaApp` executable, and Swift test target.
App packaging is handled by the build script so it does not require a generated
Xcode project or third-party project generator.

## Workflow

Choose or drop a folder, pick an action, and click Preview Changes. Review the current and
proposed relative paths and select the changes to apply. Directory creation is
included in the review and operation dependencies are validated by the engine.
Selecting all changes uses a compact selection, including for large plans.

Duplicates move to `.sorta/holding` under the selected folder. Holding files
does not reclaim disk space. They remain available for undo. Permanent deletion
is deliberately absent from the native app.

Use Rules to edit destinations, keywords, and files to skip. The More menu
opens the YAML editor for advanced syntax. Unsupported documents open there
automatically. Saving checks the on-disk revision and validates the rules.
At equal priority, specific matches take precedence over a standalone catch-all.
The existing
CLI rule syntax, match semantics, and ignore engine remain the authority.

**Global Rules** in the sidebar edits `~/.sorta/config` even with no folder open.
Select a folder and use **Organize**, **Rules** or **History** (⌘1, ⌘2, ⌘3).
Saving folder rules creates or updates that folder’s `.sorta/config`. A folder
override replaces the global list. Use ⌘O to add a folder.

**Auto-Sort** is off by default. Switch it on in Organize for each folder you
want to watch. Sorta remembers these choices and watches all enabled folders
while the app runs. New top-level files must have unchanged size, modification
time and identity across observations five seconds apart. This is a settling
delay, not a guarantee that a writer has closed the file. Hidden files, common
partial downloads, symlinks, existing files and subfolders are skipped. Files
added while Sorta is closed require a manual preview. Saved rules apply, and
History shows automatic moves with the same undo controls as manual sorts.
Removing a folder from the sidebar stops its watcher and leaves files intact.

The app offers three local actions. Settings → Command Line copies a read-only
preview command that runs the bundled CLI. External assistants can use
[Sorta’s JSON commands](../README.md#automation-and-ai-assistants) without a
provider key. The older CLI provider commands remain available separately.

## Verification

```sh
./scripts/test-macos.sh
```

This runs Go vet and race tests, builds the helper, executes the Swift tests
against it, builds the app, runs real-helper normal/adversarial fixtures, and
checks the packaged Swift-to-Go handshake.

Some Command Line Tools installations let `swift test` build a bundle without
actually launching Swift Testing. `scripts/test-swift.sh` compiles a standalone
runner from the same test declarations, using the selected toolchain's Testing
framework and macro plugin. It pins the macOS target and SDK explicitly and
executes the resulting test binary. It does not report bundle compilation as a
successful test run.

Useful individual checks:

```sh
go test -race ./...
go test ./internal/protocol -fuzz FuzzDecode -fuzztime 5s
go test ./internal/transactions -run '^$' -bench BenchmarkApply1000Moves -benchtime 1x
SORTA_TEST_ENGINE="$PWD/dist/macos/sorta-engine" ./scripts/test-swift.sh
python3 scripts/test-engine.py --engine dist/macos/sorta-engine
dist/macos/Sorta.app/Contents/MacOS/Sorta --smoke-test
```

Test fixtures live in temporary directories. Model tests use fake clients;
provider credentials and paid API calls are not required for CI. Transaction
tests inject failures and terminate subprocesses at mutation boundaries, then
verify recovery preserves file contents and avoids overwriting other files.

## Storage and recovery

- Desktop engine defaults: `~/Library/Application Support/Sorta` and
  `~/Library/Caches/Sorta`.
- Native preferences and saved folder bookmarks: the app's UserDefaults domain.
- Existing global rule configuration: `~/.sorta/config`, unless overridden.
- Project rules: `<selected root>/.sorta/config`.
- Authoritative journals and staged files:
  `<selected root>/.sorta/transactions/<transaction ID>/`.
- Duplicate holding area: `<selected root>/.sorta/holding/`.

The updated CLI and desktop app share root-local durable transactions and a
per-user mutation lock, even when their application data directories differ.
`sorta history <directory>` reads the durable records for that folder;
`sorta history` retains the legacy global history view. `sorta undo <directory>`
can undo a native transaction. Old CLI binaries do not participate in the new
locking protocol and should not mutate the same tree concurrently.

An interrupted transaction is recovered through the app's recovery action.
Recovery rolls incomplete work back; it never automatically replays an apply.
An occupied restore location or modified staged file requires attention.
Keep the original files, holding area, and transaction records until recovery
is resolved. Do not manually clear `.sorta` as if it were disposable cache.

The CLI's irreversible legacy path uses `.sorta/legacy-transactions`. If an old
operation stopped with staged files but no durable path journal, the engine
reports the location and requires manual inspection. It does not guess where
those files originally lived or silently remove them.

File changes use same-volume exclusive moves and reject unsupported paths.
Cloud placeholders, symbolic links, Finder aliases, and package internals are
skipped or rejected. A multi-file transaction is not isolated from other apps
writing the same files. Crash tests establish process-interruption recovery;
they do not establish power-loss guarantees on every filesystem.

## Public distribution

The local machine must have a Developer ID Application signing identity and a
notarytool credential profile to create a notarized DMG:

```sh
SIGNING_IDENTITY='Developer ID Application: Your Name (TEAMID)' \
NOTARY_PROFILE='sorta-release' \
APP_VERSION=0.1.0 \
APP_BUILD_NUMBER=1 \
./scripts/package-macos.sh
```

Set `NOTARY_KEYCHAIN` when the profile is stored in a specific keychain. The
script signs nested code before the app, notarizes and staples the app, checks
Gatekeeper assessment, creates the DMG, then signs/notarizes/staples that image.
It exits before release work if signing configuration is absent.

The manual `macos-release.yml` workflow runs only from `main` and uses the
`macos-release` environment. Configure that environment's allowed deployment
branch/reviewers and these secrets before dispatching it:

- `MACOS_SIGNING_CERTIFICATE_BASE64`
- `MACOS_SIGNING_CERTIFICATE_PASSWORD`
- `MACOS_SIGNING_IDENTITY`
- `APPLE_ID`
- `APPLE_TEAM_ID`
- `APPLE_APP_PASSWORD`

The workflow uploads a notarized DMG artifact; it does not publish a release.
Regular macOS CI uploads a ZIP preserving app executable permissions. Existing
CLI tag releases use `v*`; desktop packaging is separate.

Developer ID signing, notarization, a clean downloaded-app Gatekeeper run,
and testing on another physical Mac require the appropriate credentials and
environment. A successful ad-hoc local build does not establish those results.
