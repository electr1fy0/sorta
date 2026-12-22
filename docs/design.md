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
5. Undo is a new plan, with the same checks.
6. One lock per user covers the app and the command.

## Where things are

| | |
|---|---|
| `~/.sorta`, or `SORTA_DIR` | Rules, history, previews and the app's settings |
| `FOLDER/.sorta/config` | Rules for one folder |
| `FOLDER/.sorta/duplicates` | Copies that were set aside |

History from v0.7.0 can still be read and undone.

## Watching

The app looks at watched folders every three seconds. Files that were there when watching started
are left for the user. New ones are sorted by rule once they have stopped changing for five seconds.
Unfinished downloads wait, and a file the user puts back stays put. While watching is off, new
files are left alone too.

## The skill for agents

`crates/sorta-app/src/skill.txt` is what the app adds to agents. Claude Code reads it from
`~/.claude/skills`, and the others from `~/.agents/skills`. It is short and sends the agent to
`sorta guide`, because a skill that was added is never changed by an update.

## Rune

Rune is young and its API changes, so `Cargo.toml` pins one commit. Upgrade it in a commit of its
own, together with `RUNE_REV` in `.github/workflows/package.yml`. Only `sorta-app` uses it.
