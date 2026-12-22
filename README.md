# Sorta

Sorta tidies a folder. It puts files in the right place by simple rules, sets aside duplicates and
cleans up file names. You see every change first, and you can undo it.

It is a desktop app for macOS, Windows and Linux, and a `sorta` command for terminals, scripts and
AI agents. The app comes with the command.

![Sorta showing where the files in Downloads will go](assets/screenshot.png)

## Install

macOS and Linux:

```bash
curl -fsSL https://raw.githubusercontent.com/electr1fy0/sorta/main/install.sh | sh
```

Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/electr1fy0/sorta/main/install.ps1 | iex
```

This installs the app and the `sorta` command, for your user only. Run it again to update.

<details>
<summary>Other ways</summary>

[Releases](https://github.com/electr1fy0/sorta/releases) has the same app as a `.dmg`, a Windows setup
program, a `.deb` and an `.AppImage`. macOS blocks a copy downloaded in a browser the first time,
because it isn't signed with an Apple certificate. Allow it under System Settings > Privacy &
Security. To add the command from the `.dmg`, setup program or `.AppImage`, open Settings in Sorta and
choose **Install**.

To get only the command, download the `sorta_…` archive for your system, or build it:

```bash
cargo install --git https://github.com/electr1fy0/sorta sorta-cli
```

</details>

## The app

Pick a folder. Sorta shows where each file would go. Untick what should stay, then move the rest.

- **Tidy** follows your rules, or a request in plain words such as "put screenshots together".
- **Duplicates** finds identical files and sets the extra copies aside. It never deletes them.
- **Rename** gives files one letter case, or lets AI choose clearer names.
- **Watch for new files** sorts files as they arrive. Sorta stays in the menu bar or system tray
  after you close its window, and you can turn watching on and off there.
- **History** undoes any change.

## The command

```bash
sorta sort ~/Downloads                          # preview, then ask
sorta duplicates ~/Photos
sorta rename ~/Screenshots --case kebab
sorta agent ~/Projects "group these by client"
sorta undo ~/Downloads
```

Only files directly in the folder are touched, unless you add `--recursive`. `sorta --help` lists
everything.

### For scripts and agents

Tell your agent to run `sorta guide`. It explains the whole tool on one page. With `--json`, each
command prints one line and never asks anything:

```bash
sorta sort ~/Downloads --json       # a preview with a token
sorta apply TOKEN --json            # do exactly that
sorta undo ~/Downloads --yes --json
```

## Rules

A rule is a folder and what belongs in it: file endings, or words in the name. The first match wins.
Edit rules in the app, or with `sorta config`. They live in `~/.sorta/config`, and
`sorta config init DIR` gives a folder its own.

```text
Invoices = invoice, receipt
Images = .jpg, .png, .heic
Others = *
!*.tmp
```

`*` matches everything else. `!` leaves files alone, with the same patterns as `.gitignore`.

## AI

Requests in plain words and AI names use [Groq](https://console.groq.com). Add a key in the app's
settings, or set `GROQ_API_KEY` for the command. Sorta sends file names, never what is inside.

## Development

```bash
cargo run -p sorta-app              # the app
cargo run -p sorta-cli -- --help    # the command
cargo test --workspace
scripts/package.sh                  # installers for this system, in dist/
```

[docs/design.md](docs/design.md) explains how it works. To release, set the version in `Cargo.toml`,
add its notes to `CHANGELOG.md`, then choose **Run workflow** on the
[Release](https://github.com/electr1fy0/sorta/actions/workflows/release.yml) page.

## License

MIT
