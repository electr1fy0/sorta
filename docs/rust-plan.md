# Sorta in Rust and Rune

Rewrite the Go engine, Go CLI and Swift app as one Rust workspace. The desktop
app uses [Rune](https://github.com/anomalyco/rune) and runs on macOS, Windows
and Linux. The CLI runs on the same three.

The specification is the Go engine and Swift app on the `codex/native-macos-app`
branch, which is ahead of `main`. The Rust work happens on `main`, next to the older
Go CLI, which gets deleted once the Rust version replaces it.

## Shape

Three crates, two programs:

| Crate | What it holds |
|---|---|
| `sorta-core` | Rules, ignore patterns, scanning, hashing, planning, transactions, undo, recovery, folder watching, AI provider. No UI. |
| `sorta-cli` | The `sorta` command, terminal review, JSON output for scripts |
| `sorta-app` | The Rune desktop app |

Both programs call `sorta-core` directly. The app runs scans and moves on a
worker thread and passes results to the window. There is no helper process and
no wire protocol: they existed because Swift could not call Go. If the app dies
during a move, the journal on disk is what recovers it, as it is today.

Platform-specific file code sits in one module of `sorta-core`, with one
implementation each for macOS, Linux and Windows.

## Rules that do not change

These are what make Sorta safe to point at a real folder.

1. Every manual change is previewed first. Apply only runs operations from that plan.
2. Files are checked again just before they move. A changed file means a new preview.
3. A move never overwrites anything. This uses the OS's exclusive rename, not a check beforehand.
4. Intent is written to a journal before each move, so an interrupted job can be rolled back.
5. Undo is a new transaction with the same checks.
6. One lock per user covers the app and the CLI.
7. Duplicates go to `.sorta/holding`. Only the CLI's `--nuke` deletes, and the app never does.

## What stays compatible

The latest release, v0.7.0, has only the older CLI. The Mac app, `sorta machine`
and the new transaction journal have never been in a release.

| Keep | Drop |
|---|---|
| `.sorta/config` and `~/.sorta/config`, both YAML and shorthand, and `SORTA_DIR` | The engine's stdio protocol and `sorta machine serve` |
| CLI commands, aliases and flags | Byte-identical review tokens between Go and Rust |
| `sorta machine` rules, preview, apply, undo and history as one-shot JSON commands | Running Go and Rust versions on the same folder at once |
| Reading v0.7.0 history and the current version 1 journals, so existing jobs can be undone | Moving Mac app preferences and bookmarks. Folders are added again |
| Release archive names, so `sorta update` can find the Rust build | `go install`. Cargo and release downloads replace it |

## Platform work

| | macOS | Windows | Linux |
|---|---|---|---|
| Exclusive move | `renamex_np` | `MoveFileExW` without replace | `renameat2` |
| Lock between processes | Exists in Go | **Missing in Go.** Must be built before Windows writes are enabled | Exists in Go |
| Protection from swapped folders mid-move | Exists in Go | Weaker in Go, path checks only. Needs handle-based checks | Exists in Go |
| Menus | Rune native menus | Rune native menus | In-window menu |
| Package | Signed, notarized DMG | Installer and ZIP | AppImage and tar.gz |

App settings and saved folders go in one JSON file in each platform's config
directory. Shortcuts use Cmd on macOS and Ctrl elsewhere.

## Rune

Rune is pre-release and its API still changes. Pin one commit, commit
`Cargo.lock`, and upgrade in its own PR. Keep Rune types inside `sorta-app`.

Its docs list what the app needs on all three systems: virtual rows, text
editing, folder picking, folder drops, accessibility and headless rendering for
tests. Linux has no native menu bar. Its `rune bundle` command builds the packages
for all three. None of this has been tried with Sorta yet, so step 1 tests it.

## Steps

Each step ends in something you can run.

1. **Try Rune.** A throwaway window with a 10,000-row list, checkboxes, a text
   editor, the folder picker and folder drop. Run it on a Mac, Windows and Linux.
   *Done when* it scrolls smoothly, works by keyboard and a screen reader can read
   it on all three. If something is missing, decide then whether to work around it.
2. **Preview from the CLI.** Workspace, CI on all three systems, config, ignore,
   scanning, rules, case renames, duplicates. `sorta machine preview` and `--dry-run` work.
   *Done when* the plans match the Go version on a shared set of sample folders.
3. **Move and undo.** Journal, lock, apply, undo and recovery on all three systems.
   *Done when* killing the process at every journal step loses no file, and an
   occupied destination is never overwritten.
4. **Finish the CLI.** Terminal review, config commands, history, `large`,
   `check-ignore`, AI goals and AI rename, `--nuke`, `update`.
   *Done when* every v0.7.0 command works. This can ship as a release by itself.
5. **Build the app.** Organize, duplicates, Rules, History, Settings, recovery and
   Auto-Sort, in that order.
   *Done when* it does everything the Swift app does, on all three systems.
6. **Package and switch.** Signed builds, install and update tests on clean
   machines, then delete the Go, Swift and Python code and their workflows.

Step 1 comes first because it can change the plan. Step 5 needs steps 1 and 3.

## Tests

- Port the existing Go and Swift tests along with the code they cover. Skip tests
  for the protocol and helper.
- Run Go and Rust previews on the same sample folders in CI until step 6.
- Kill a real process at each journal step, restart and check every file.
- Race a file swap between preview and move, and two processes on one folder.
- Cover paths that differ by system: case-only renames, Unicode names, reserved
  Windows names, long paths, symlinks and junctions.
- Drive the app with Rune's headless mode. Check screen readers and text input by
  hand before a release.
- Use temporary folders and a fake AI provider. Never a real folder or a real key.

## Not in this rewrite

iOS, Android or web versions, new features, plugins, background sorting while the
app is closed, moves across drives, network drives, and permanent delete in the app.
