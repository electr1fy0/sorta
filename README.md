<div align="center">

<img src="assets/icon.svg" width="112" alt="">

# Sorta

**Put files where they belong, by simple rules.**<br>
See every change first, and undo it.

[![Latest release](https://img.shields.io/github/v/release/electr1fy0/sorta?color=2f7fe0)](https://github.com/electr1fy0/sorta/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/electr1fy0/sorta/ci.yml?branch=main&label=CI)](https://github.com/electr1fy0/sorta/actions/workflows/ci.yml)
[![macOS, Windows and Linux](https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux-555)](#install)
[![MIT license](https://img.shields.io/badge/license-MIT-3da639)](LICENSE)

[Website](https://trysorta.app) · [Help](https://trysorta.app/help/) · [Download](https://github.com/electr1fy0/sorta/releases/latest) · [Changelog](CHANGELOG.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/sort-dark.png">
  <img src="assets/screenshots/sort.png" width="860" alt="Sorta showing where the files in Downloads will go">
</picture>

</div>

Sorta sorts a folder, clears out extra copies and cleans up file names. It is a desktop app for macOS,
Windows and Linux, and a `sorta` command for terminals, scripts and AI agents. The app comes with the
command.

## Install

macOS and Linux:

```bash
curl -fsSL https://get.trysorta.app | sh
```

Windows, in PowerShell:

```powershell
irm https://get.trysorta.app | iex
```

This installs the app and the `sorta` command, for your user only. Both update
themselves after that. You can turn that off in Settings, and update with `sorta update` instead.

<details>
<summary>Other ways</summary>

[Releases](https://github.com/electr1fy0/sorta/releases) has the same app as a `.dmg`, a Windows setup
program, a `.deb` and an `.AppImage`. macOS blocks a copy downloaded in a browser the first time,
because it isn't signed with an Apple certificate. Allow it under System Settings > Privacy &
Security. To add the command from the `.dmg`, setup program or `.AppImage`, open Settings in Sorta and
choose **Install** under Integrations.

To get only the command, download the `sorta_…` archive for your system, or build it:

```bash
cargo install --git https://github.com/electr1fy0/sorta sorta-cli
```

</details>

## The app

Pick a folder and choose how to sort it: by type, by month, or by rules of your own. Sorta shows where
each file would go. Untick what should stay, then move the rest.

<table>
<tr>
<td width="50%"><img src="assets/screenshots/new-rule.png" alt="Making a rule, with the files that fit and their new names"></td>
<td width="50%"><img src="assets/screenshots/conditions.png" alt="The rules of a folder, with templates beside them"></td>
</tr>
<tr>
<td><b>Make a rule</b> by searching. The files that fit show their new place and name while you type.</td>
<td><b>Order your rules.</b> When two fit a file, the top one wins. Keep sets of them as templates.</td>
</tr>
<tr>
<td><img src="assets/screenshots/rule-folders.png" alt="A rule that moves folders that mostly hold images"></td>
<td><img src="assets/screenshots/history-files.png" alt="History, listing the files of one move"></td>
</tr>
<tr>
<td><b>Sort whole folders</b> by their name, size, age or what is inside.</td>
<td><b>Undo anything.</b> History undoes a whole change or one file of it.</td>
</tr>
</table>

- **Sort** by type, name, age, size, the website a file came from, or the text inside it, also in a
  scan or a photo of a receipt. On a Mac, rules can read and add Finder tags.
- **Rename** files, or build new names from what is inside them: the date and place of a photo, the
  artist and title of a song, the title of a PDF, or a date or invoice number in a document.
- **Clear out extra copies.** Type `copies` in the search above a folder to find identical files, then
  put the extra ones in the Trash or a folder.
- **Drop files** on Sorta's window to sort them by your rules. A Mac also takes them on the menu bar icon.
- **Sort with Sorta** is in the right-click menu of folders.

### It can keep watch

Turn on the switch below a folder’s files and Sorta sorts them as they arrive. It stays in the menu bar or system
tray after you close its window. Click it there to see what arrived today and where it is now, to put a
file back, or to pause watching.

<div align="center">
<img src="assets/screenshots/today.png" width="360" alt="Today's files and where each one went">
</div>

The main actions have keyboard shortcuts, such as <kbd>⌘</kbd><kbd>↩</kbd> to move the files and
<kbd>⌘</kbd><kbd>N</kbd> to add a rule. Settings lists them all. On Windows and Linux, use Ctrl.

## The command

```bash
sorta sort ~/Downloads                          # preview, then ask
sorta do ~/Downloads --type dmg --older-than "30 days" --trash
sorta do ~/Photos --extra-copy --trash --subfolders
sorta do ~/Downloads --every --clean            # no more "(1)", "copy" and "final_v3"
sorta watch ~/Downloads                         # sort new files as they arrive
sorta undo ~/Downloads
```

`do` takes the same conditions and actions as a rule in the app, and does them once. Only files
directly in the folder are touched, unless you add `--subfolders`. `sorta --help` lists everything.

### For scripts and agents

Sorta has no AI of its own, and needs no account or key. To sort by asking in plain words, use the
agent you already have. **Copy setup prompt**, in the app's setup and in Settings, gives you a prompt that
makes any agent add the Sorta skill itself. After that, just ask. The skill only sends the agent to
`sorta guide`, which explains the whole tool on one page, so it stays right after updates.

With `--json`, each command prints one line and never asks anything:

```bash
sorta sort ~/Downloads --json       # a preview with a token
sorta apply TOKEN --json            # do exactly that
sorta undo ~/Downloads --yes --json
```

For anything rules can't do, such as clearer names, the agent sends its own list of changes. It gets
the same preview and undo:

```bash
echo '{"IMG_2041.jpg": "Lisbon/Tram.jpg", "scan3.pdf": "Taxes/"}' | sorta move ~/Downloads --json
```

## Rules

A rule says which files or folders it is about, and what happens to them. Make them in the app, or
with `sorta rules`. Every folder has its own, in `.sorta/config` inside it:

```yaml
top_rule_wins: true

rules:
  - trash: true
    keywords: [.dmg]
    older_than: 30 days

  - folder: Images
    keywords: [.jpg, .png, .heic]

  - folder: Invoices
    keywords: [invoice, receipt]
```

**Rules**, above a folder's files, opens its rules. **Never touch** there leaves your own files alone. Unfinished downloads, lock files and
system files are always left alone.

A rule's folder can also be anywhere else, such as `~/Pictures` or an external disk. Write it in full.
Undo brings the files back.

Changing the rules of one folder never changes another. Choose the folder at the top of **Rules**, or add
`--in DIR` to `sorta rules`. Without it, that is the folder you are in.

Sorta never takes files out of a code project, an app or a photo library. Whole folders move only when you
sort, not by watching.

A rule can also name the files it moves, so an invoice arrives in Invoices as `2026-12 Acme.pdf`. Set
it in the app, or add it on the command line:

```bash
sorta rules add --name invoice --move Invoices --rename "{year}-{month} {name}" --clean
```

It can ask for more than a name: a file's age, its size, the website it came from, or text inside it,
also in a scan or a photo of a receipt. Files can go to the Trash, or to a folder for each month:

```bash
sorta rules add --type dmg,pkg --older-than "30 days" --trash
sorta rules add --name screenshot --older-than "1 month" --move "Archive/{year}-{month}"
sorta rules add --text "account statement" --move Bank
```

Text is read on your computer. On Linux, pictures and scans need Tesseract (`tesseract-ocr`), and
scanned PDFs need `poppler-utils` too.

`sorta guide` lists everything a name can be built from. Photo places are looked up on your computer,
in a list of towns from [GeoNames](https://www.geonames.org) ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)).

## Development

```bash
cargo run -p sorta-app              # the app
cargo run -p sorta-cli -- --help    # the command
cargo test --workspace
scripts/package.sh                  # installers for this system, in dist/
```

[docs/design.md](docs/design.md) explains how it works. To release, set the version in `Cargo.toml`,
add its notes to `CHANGELOG.md`, then choose **Run workflow** on the
[Release](https://github.com/electr1fy0/sorta/actions/workflows/release.yml) page. It publishes the
installers CI already built and tested for that code, and waits for CI if it is still going.

## License

[MIT](LICENSE) © Ayush Pandey
