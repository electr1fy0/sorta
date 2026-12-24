# Sorta

Sorta tidies a folder. It puts files in the right place by simple rules, sets aside duplicates and
cleans up file names. You see every change first, and you can undo it.

It is a desktop app for macOS, Windows and Linux, and a `sorta` command for terminals, scripts and
AI agents. The app comes with the command.

![Sorta showing where the files in Downloads will go](assets/screenshot.png)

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
choose **Install**.

To get only the command, download the `sorta_…` archive for your system, or build it:

```bash
cargo install --git https://github.com/electr1fy0/sorta sorta-cli
```

</details>

## The app

Pick a folder. Sorta shows where each file would go. Untick what should stay, then move the rest.

- **Sort** puts files into folders by your rules.
- **Find extra copies** finds identical files and moves all but one to the Trash or a folder.
- **Rename files** cleans up names, or builds new ones from what is inside a file: the date and place of a
  photo, the artist and title of a song, the title of a PDF, or a date or invoice number written in a
  document. It can also find and replace text.
- **Watch for new files** sorts files as they arrive. Sorta stays in the menu bar or system tray
  after you close its window. Click it there to see what arrived today and where it is now, to put
  a file back, and to turn watching on or off. **Settings** has a switch for each folder.
- **History** lists what Sorta did, day by day. It undoes any change, or just one of its files, and finds a file by
  name to tell you where it is now. If you moved a file yourself or put it back, **Sort again** hands it back to
  your rules.

The main actions have keyboard shortcuts, such as <kbd>⌘</kbd><kbd>2</kbd> to find extra copies,
<kbd>⌘</kbd><kbd>3</kbd> to rename and <kbd>⌘</kbd><kbd>↩</kbd> to move the files. Settings lists them all. On Windows and Linux, use Ctrl.
<kbd>⌘</kbd><kbd>Q</kbd> closes the window and leaves Sorta in the menu bar. **Quit** is there.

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

A rule is a folder and what belongs in it: file endings, or words in the name. When two rules
fit a file, the top one wins. Drag them into the order you want in the app, or change them with
`sorta rules`. Every folder has its own rules, in `.sorta/config` inside it.

```text
Invoices = invoice, receipt
Images = .jpg, .png, .heic
Others = *
!*.tmp
```

`*` matches everything else. `!` leaves files alone, with the same patterns as `.gitignore`.

A rule's folder can also be anywhere else, such as `~/Pictures` or an external disk. Write it in full.
Undo brings the files back.

Changing the rules of one folder never changes another. Choose the folder at the top of **Rules**, or add
`--in DIR` to `sorta rules`. Without it, that is the folder you are in.

Sorta never takes files out of a code project, an app or a photo library.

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

MIT
