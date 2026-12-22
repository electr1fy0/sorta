# How Sorta works

| Crate | What it holds |
|---|---|
| `sorta-core` | Rules, scanning, plans, moves, undo, crash recovery and watching. No interface. |
| `sorta-cli` | The `sorta` command |
| `sorta-app` | The desktop app, built with [Rune](https://github.com/anomalyco/rune) |

Both programs call `sorta-core` directly. The app does slow work on other threads and sends the
results to its window.

## Plans

Sorting, setting duplicates aside, renaming, a list of moves from an agent and undo all make the same
thing: a plan, which is a list of file moves. Nothing else changes files, except `sorta duplicates --nuke`, which
deletes.

1. A plan is shown before it is applied, except for folders the user chose to watch.
2. Each file is checked again just before it moves. If it changed, it is skipped, with a reason.
3. A move never overwrites a file. The system's own exclusive rename guarantees this.
4. A record is written before the first move. After a crash, `recover` uses it to put files back.
5. Undo is a new plan, with the same checks. One file can be put back alone, and then the rest can
   still be undone.
6. One lock per user covers the app and the command.

## Where things are

| | |
|---|---|
| `~/.sorta`, or `SORTA_DIR` | Rules, history, previews and the app's settings |
| `FOLDER/.sorta/config` | Rules for one folder |
| `FOLDER/.sorta/duplicates` | Copies that were set aside |

History from v0.7.0 can still be read and undone.

## Names

`sorta-core/src/names` makes new names. A recipe cleans up, replaces text, fills in a pattern and
changes the letter case, in that order. The Rename tab, `sorta rename` and rules share it.

- Doing the same rename twice changes nothing: a pattern recognises the names it made before.
- Two files never get the same name. The second one gets a 2.
- Details come from inside the file. A broken file has no details, and is never an error.
- A photo's place comes from `places.bin`, made from GeoNames by `scripts/places.py`. Nothing is sent
  anywhere.

## Rules

A rule looks at the name first, then at its conditions in `sorta-core/src/conditions.rs`. Files are only
opened when a rule with a condition could win.

- **Age** counts from when a file arrived where it is, or last changed if that was later. A download can
  say it last changed years ago, so its own date isn't enough.
- **Website** is what the browser noted on the file. A Mac and Windows keep it. Few browsers on Linux do.
- **Text** is on the first 20 pages of a PDF. Scans and PDFs with a password have none.
- A condition that can't be read turns its rule off, because the rule would take too many files without it.
- Files in the folders that rules fill are looked at again, but only a rule about age may move them.
- Files go to the system's Trash last. That step isn't rolled back after a crash, and the files are safe
  there. Undo takes them out again where the system allows it.

## Watching

The app looks at watched folders every three seconds. Files that were there when watching started
are left for the user. New ones are sorted by rule once they have stopped changing for five seconds.
Unfinished downloads wait, and a file the user puts back stays put. While watching is off, new
files are left alone too.

Every ten minutes it also looks for files that became old enough for a rule. In the folders that rules
fill, it only touches files that Sorta put there.

A click on the menu bar icon, with either button, opens a window with today's arrivals, each with its
own undo, and a switch for each folder. The arrivals come from the history: records of watched files
say `arrivals`. On a Mac the window is Liquid Glass, or the older see-through material before macOS
26. It is solid on Windows and Linux. Linux doesn't tell an app where its icon is, so there it is a
normal window, and the icon also has a short menu.

## The keyboard

`crates/sorta-app/src/shortcuts.rs` has every shortcut in one place. The menus and the list in Settings
are made from it. Shortcuts do nothing while a dialog is open, and undo is left to a text field that
has the focus. Holding the keys down counts once, because after a move the files that were left out
are checked again.

## The skill for agents

`crates/sorta-app/src/skill.txt` is what the app adds to agents. Claude Code reads it from
`~/.claude/skills`, and the others from `~/.agents/skills`. It is short and sends the agent to
`sorta guide`, because a skill that was added is never changed by an update.

## Rune

Rune is young and its API changes, so `Cargo.toml` pins one commit. Upgrade it in a commit of its
own, together with `RUNE_REV` in `.github/workflows/package.yml`. Only `sorta-app` uses it.
