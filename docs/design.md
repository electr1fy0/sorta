# How Sorta works

| Crate | What it holds |
|---|---|
| `sorta-core` | Rules, scanning, plans, moves, undo, crash recovery and watching. No interface. |
| `sorta-cli` | The `sorta` command |
| `sorta-update` | Finding, checking and installing new versions, for both programs |
| `sorta-thumbnail` | Small pictures of files, from macOS and Windows |
| `sorta-read` | Text in pictures and scans, read by the system |
| `sorta-words` | What typed sentences mean, for the app and the command |
| `sorta-app` | The desktop app, built with [Rune](https://github.com/anomalyco/rune) |

Both programs call `sorta-core` directly. The app does slow work on other threads and sends the
results to its window.

## Plans

Sorting, setting duplicates aside, renaming, a list of moves from an agent and undo all make the same
thing: a plan, which is a list of file moves. Nothing else changes files.

1. A plan is shown before it is applied, except for folders the user chose to watch.
2. Each file is checked again just before it moves. If it changed, it is skipped, with a reason.
3. A move never overwrites a file. The system's own exclusive rename guarantees this. When a rule's
   folder already has a file of that name, the new one is planned as `name 2`, and files that belong together
   get the same number. A move to a path that someone spelled out is skipped instead.
4. A record is written before the first move. After a crash, `recover` uses it to put files back.
5. Undo is a new plan, with the same checks. One file can be put back alone, and then the rest can
   still be undone. So can files that undo had to skip, once they are back where Sorta left them.
6. One lock per user covers the app and the command.

Not every file with the same content as another is an extra. The same license or certificate can be needed in
several folders. A copy is clear (`duplicates::extras`) if its name or a folder of it says it is a copy, or if it is next to the
file that is kept or another of its group. The second doesn't count for names that only differ in a number (animation
frames, scan slices), for files a program reads by name (code, settings, labels, data, files without an ending) or
in an icon set. The rest are `Operation::optional`: they only go if someone picks
their ids, so `--yes`, saved rules and watched folders leave them. A folder named like a copy of its neighbour
(`Review - Copy`) is a `FolderCopy`: one line in the list, and what differs in it stays. Once its files are gone, the
empty folders in it are removed.

Extra copies are set aside or go to the system's Trash, whichever the user picks. Either way, both the copy and
the one that stays are read again in full first.

## Where things are

| | |
|---|---|
| `~/.sorta`, or `SORTA_DIR` | Rules, history, previews and the app's settings |
| `FOLDER/.sorta/config` | The rules of a folder |
| `FOLDER/.sorta/duplicates` | Copies that were set aside |

History from v0.7.0 can still be read and undone.

## Names

`sorta-core/src/names` makes new names. A recipe cleans up, replaces text, fills in a pattern and
changes the letter case, in that order.

- Doing the same rename twice changes nothing: a pattern recognises the names it made before.
- Two files never get the same name. The second one gets a 2.
- Details come from inside the file. A broken file has no details, and is never an error.
- The app shows a pattern as text with pieces. The id of a piece is its block as it is written, so
  the pattern itself is the same as in rules.
- A photo's place comes from `places.bin`, made from GeoNames by `scripts/places.py`. Nothing is sent
  anywhere.

## Rules

The rules are kept in the order in which they win, and the first that fits a file decides. Reading a file
puts them in that order (`Config::arrange`):

- The files that Sorta writes say `top_rule_wins: true`. In a YAML file without it the lower rule wins, and
  a rule for everything else comes last, because every file meant that up to v0.9.1. Changing a rule
  writes the whole file in the new order, and sorts every file as before.
- The short format of v0.7.0, `Images = .jpg`, always had the top one win.
- `priority` in a file moves a rule up while reading. It isn't written again, because the order says the
  same. Below zero means that the rule is off: it keeps its place, and takes no files. That is how the switch in the
  list is written, because older versions know it too.
- A rule that can't be read isn't used either, but that is a mistake and not a choice. It isn't in the list, the page
  says what is wrong with it, and `config.backup` keeps it when the rules are saved.
- A new rule goes to the top. Rules for everything else stay below the ones that can be dragged.

A rule's folder is inside the sorted one, or written in full, such as `~/Pictures` or `/Volumes/Backup`
(`sorta-core/src/elsewhere.rs`):

- A plan's paths are from its folder, except the ones that go elsewhere, which are full paths.
- Outside the home folder the folder has to exist, up to the first date in it. So nothing is made where a
  disk that isn't connected would be, and files stay until it is.
- System folders, apps, libraries and Sorta's own folders are refused.
- Across disks a file is copied under a hidden name, renamed into place and only then removed. Recovery
  clears a half-made or extra copy.
- While watching, a rule may not send a file back to a folder that Sorta once moved it out of, so two
  watched folders can't pass it back and forth.

Every folder has its own rules, so a change to one can't surprise anyone in another.

- They are in `FOLDER/.sorta/config`. If that can't be written, and for the home folder, whose `.sorta` is Sorta's own,
  they are in `folders/` in the data folder. There can be no more than one that counts: the latter comes first.
- Up to v0.10.0, folders without rules shared `~/.sorta/config`. The app gives each folder in the list a copy when it
  starts, so nothing sorts differently. It never changes the shared file, so an older version still works.
- A folder without rules, such as one that only `sorta sort` was used on, goes by that file if it exists, or else by the
  rules that Sorta comes with. The first change gives it a copy. A folder that is added in the app gets the latter.

Templates are rules to pick from, one or several under a name (`templates` in the data folder,
`sorta-core/src/templates.rs`). They do nothing by themselves, and a folder gets its own copies. The app shows them
beside the rules of a folder, or below them in a window narrower than 900 points.

```yaml
templates:
  - name: School
    rules:
      - folder: Notes
        keywords: [.pdf]
```

- The rules in one are written as in a rules file, and the first wins. A template with several needs a name, which no
  other has, ignoring case. A file with only `rules:`, as written before, is one template for each rule.
- Adding a template to a folder adds the rules that the folder lacks, on top and in their order.
- No rule remembers which template it came from. A folder has a rule of a template if one of its rules does the same
  (`Rule::same_as`), so a rule that was changed there is that folder's own business. Whether a folder can still take
  a copy (`App::has_rule`) doesn't count looking into folders inside.
- When a rule of a template changes, the app asks which of the folders that have it should change too. Adding or
  removing a rule of a template changes no folder.
- Until someone changes them, there are two: `By type`, with the rules that Sorta comes with except Installers, and
  `By month`, one rule that puts every file in a folder for its month.

A rule can have a name (`name`), only for people. Without one it goes by its folder (`Rule::title`). `same_as` ignores
it, so a folder can call its copy of a template something else.

A rule has lists of words. A name has to fit every list, and one word of a list is enough. That is all there is to
"and" and "or", unless the rule says `fit: any`: then one list or condition is enough. The builder shows each list as a
line.

- In a file, one list is `keywords`, and `match: all` makes each word a list of its own, as before. Several lists are
  `all_of`, which older versions don't know. They skip such a rule, but only if it has no other condition. Up to v0.10.0,
  one with an age or a size takes every file that meets that.
- `images` in the builder is only a quick way to write the endings, and the file has them. It is shown again if all of
  them are there. The kinds are the ones in the rules that Sorta comes with (`KINDS` in `config.rs`).
- "Starts with", "ends with" and "is" are saved as regular expressions, which every version reads (`Matcher::at`).
- What a file must not have is `not(...)`: `from: ["not(x.com)"]`, `text: ["not(draft)"]`, and `older_than: not(7 days)`
  for newer files. Older versions can't read such an age and leave out the rule, and look for the others literally. So
  they take fewer files, never more.

The builder (`builder.rs`, `ideas.rs` and `view/rule.rs` in the app) replaces the page while it is open.

- What is typed in the search is read as a few ideas (`ideas`), by plain matching. The one that is picked already counts
  in the list of files. Another type joins the line that is there, because no file has two. Another word for the name is
  a new line, because that narrows it down.
- The files come from `Sorta::try_rule`, which makes a real plan for this one rule. So the places and names are exact.
  It also says which files a rule above takes, and which are in place already. "Do it once" applies that plan.
- What happens has a fixed order: clean up, replace, name, letter case, move or Trash, copy, command.
- `subfolders: true` looks in the folders inside, but not in projects or in the folders that rules fill, with all that is
  in them. Only a rule about an age of days or longer takes a file out of those. It is on for rules that someone makes in
  the app, off for the ones that Sorta comes with, and a file without it means what it did. Watching never looks inside.
- A folder that has rules of its own is left to them, whether it is in the sidebar or not. No rule of a folder around it
  takes a file out of it or moves it, the preview says why, and so does `sorta why`.
- Up to v0.10.0 a folder could include subfolders for all of its rules (`subfolders` in `app.json`). The app turns it on
  in each of its rules when it starts (`App::update_rules`). 
- `stay: true` only renames. A name that has what the rule adds is left alone, so watching never adds it twice. For a
  pattern, only dates, times and words can tell that (`Recipe::surely_made`), as any two words look like
  `{place} {name}`. Older versions skip such a rule.
- `extra_copy: true` takes every file of a group of same ones but the one that is kept (`Copies` in `duplicates.rs`). If
  another rule throws that one away, the copies stay, so one is always left. It offers the Trash or a folder. Copies that
  earlier versions set aside are in `.sorta/duplicates`.
- Renaming and extra copies had tabs of their own up to v0.10.0, and buttons up to v0.12.0. Now the search on the page
  of a folder is the one way in (`App::start_search`), as any other mix of conditions and actions is as likely. The
  button for doing it once is the main one then, and Return in a field doesn't save a rule.
- Files can be unticked, get a typed name, or be kept instead of another copy. That counts for doing it once, and no rule
  remembers it.
- Every setting is next to what it is about, and none are behind "Advanced". Copying and commands are at the end of the
  menu for actions. The order of rules is changed on the page with rules.
- Files that get a new name stay in their folder while the folder to move to is empty.
- A file that is dropped while a rule is being made does nothing. `sorta why` says which rule takes a file
  (`Sorta::try_rules`).

A rule looks at the name first, then at its conditions in `sorta-core/src/conditions.rs`. Files are only
opened when a rule with a condition could win.

- **Age** counts from when a file arrived where it is, or last changed if that was later. A download can
  say it last changed years ago, so its own date isn't enough.
- **Age**, **not opened for**, also counts from when someone last opened the file (`platform::Opened`). A Mac notes that on
  the file (`com.apple.lastuseddate#PS`). On Windows it is the shortcut in the user's Recent folder, matched by
  name, and on Linux the list in `recently-used.xbel`. The access time isn't used, because indexers, antivirus
  and Sorta itself read files. In a rules file it is `older_than: unused(2 days)`, so that older versions leave
  out the rule.
- **Website** is what the browser noted on the file. A Mac and Windows keep it. Few browsers on Linux do.
- **Text** is read by `sorta-core/src/document.rs`: the first 20 pages of a PDF or of an office document, and
  whole text files, up to half a megabyte. PDFs with a password have none. See **Pictures and scans**.
- A condition that can't be read turns its rule off, because the rule would take too many files without it.
- Files in the folders that rules fill are looked at again, but only a rule about an age of days or longer may move
  them.
- Files go to the system's Trash last. That step isn't rolled back after a crash, and the files are safe
  there. Undo takes them out again where the system allows it.

## Typed rules

The search of the rule builder also takes a whole rule, such as `screenshots older than a week to Trash`
(`sorta-words/src/sentence.rs` reads it, `sorta-app/src/typed.rs` puts it in the builder). There is no model and no guessing:

- A language is a list of phrases (`sentence/words.rs` and `sentence/words/`), and `{}` in one is where an age, a
  size, a website or someone's own words go. The app's language and English are read together.
- A sentence is two or more parts, or one that says what to do. Anything shorter stays a search.
- What is understood is colored in the box. Other words are listed under it as not used, and then the rule isn't
  saved or run until they are changed. Parts that contradict each other are not used at all.
- The rule follows the text while it is typed. What someone changes by hand afterwards stays, and the box stops
  driving it. Clearing the box takes back what it said.
- Folder, website and tag names that exist are offered as they are typed, and Tab takes the first. Nothing else is
  offered. This works where the word that announces the name comes before it, so not for Japanese or Hindi folders.
- The number of an age or a size can be dragged sideways, or stepped with the arrow keys (`scrub.rs`). Steps get wider
  as the number grows.
- Under the box, each understood part is shown with what it became (`view/parts.rs`). Pressing one offers other
  ages, sizes, kinds or folders, taking it out, or looking for its words in names (which puts them in quotes).
  Each change is made to the words, which are then read again (`parts.rs`), so the two never disagree.
- The bar, the rule builder and `sorta say` read a sentence the same way (`meant` in `sorta-words/src/spots.rs`). What a rule can't do, such as looking
  in another folder, is said under the box, and the rule isn't saved or run.
- A change to the phrases needs its case in `sentence/tests.rs`, which has a list of sentences for each language.

## Pictures and scans

`sorta-read` reads the text in pictures, and in the first 3 pages of a PDF that has hardly any text of its own.
A PDF with a little text and no picture on those pages is only nearly empty, and isn't read that way.
Nothing leaves the computer and nothing is downloaded. A Mac uses Vision, Windows its own `Windows.Media.Ocr`,
and Linux runs `tesseract` (and `pdftoppm` for PDFs) if they are installed. If a rule needs text and it can't
be read, the plan says what to install. What was read is kept while the program runs, not on disk.

Reading can take long, and the first time a Mac reads a scan it spends about a minute getting Vision ready. So
the app first asks for a quick plan (`Request::quick`), which reads inside no file. A file that a rule can't be
sure of without that is in `Plan::pending` and has no operation, so it can't be moved. The others can be moved at
once. The list fills in while the full plan is made.

A name can take `{found date}`, the first date written in the file, and `{after:WORDS}`
(`names/found.rs`). Dates that could be two days, such as 03-04-2026, are not guessed.

## What a rule does besides moving

A rule moves its files, trashes them or only renames them. It can also convert pictures (below). One that moves or trashes can also keep a copy elsewhere (`copy_to`) and
run a command (`run`). Each hangs off a move in the plan, so the preview, the checks and undo work
as before. Files that only go along with another one get none of it.

- The order is: move, copy, Trash, and then commands. A file for the Trash stays if its copy fails.
- A copy never replaces anything. Undo sends it to the Trash if it hasn't changed.
- Rules could unzip up to v0.12.0. `unzip` in a rules file is a field that Sorta doesn't know now, so such a rule still
  moves its files, and one for the Trash is skipped.
- A command gets the file in `SORTA_FILE`, never as part of its text. It runs without the lock, for five
  minutes at most. Undo can't take back what it did.
- **A command runs only if this exact text was allowed on this computer** (`commands.json` in Sorta's data).
  Rules files can come from anywhere, also inside a downloaded folder. Typing a command into the builder or at a
  terminal allows it.

## Converting pictures

A rule with `convert: jpg` or `png` writes a new picture where it sends the file, and moves the first one to the
system's Trash (`sorta-core/src/actions/convert.rs`, the converting itself in `sorta-convert`). The new picture
is written under a temporary name, and the first one leaves only once it is there. Undo takes the first one out of
the Trash and sends the new one there, unless someone changed it, in which case it stays.

- If the Trash is emptied first, Undo can't bring the picture back, and the new one stays.
- A Mac converts with `sips`. Windows and Linux use the `image` crate, and for HEIC the system's codecs or
  libheif or ImageMagick. A file that can't be converted stays where it is, with the reason.
- Files that aren't pictures of another kind are only moved. So are GIFs, animated PNG and WebP, TIFF with
  several pages, and files that only go along with another one.
- What is see-through turns white in a JPEG (on a Mac this is up to `sips`).
- The date a photo was taken, its camera, place and colors go along. Redo after an undo doesn't convert again.

## Leaving alone, compressing and taking tags off

- A rule with `stay: true` and nothing else leaves its files as they are, and the rules below don't get them.
  The preview lists them with that as the reason. A folder rule like that keeps what is in the folder from
  file rules, and a folder with a file that a higher rule leaves alone stays too. A watched file that was
  left for being new is looked at again when it no longer is.
- `compress: true` puts the files into a zip with the folder's name, so `Archive/{year}` makes one zip a
  year, and then moves them to the Trash. No rule takes such a zip. A zip is never changed in place: a new
  one is written next to it, read back, and renamed over it. A name that is taken in it gets a number.
- Undo takes the files out of the Trash, or out of the zip if the Trash was emptied, and removes them from
  the zip. A zip with nothing left goes. An interrupted change removes what it added, unless the file is
  already in the Trash.
- `remove_tag` takes Finder tags off (only on a Mac), and Undo puts back what was there.

## Files that people move themselves

People win: Sorta doesn't follow a file to undo its move. `sorta-core/src/past.rs` looks at where the files of
past changes are, whenever the app shows them.

- Undo only takes the file that Sorta put there. The number that the disk gives a file says so, or its size
  and time where numbers change.
- Many apps save a file as a new one with the same name, so a new file there counts as an edit. It doesn't if it is
  older than the move and wasn't created with the first one, if Sorta put it there itself, or if the first file
  still exists elsewhere. Linux can only look for that one in the same folder tree, so a newer file with the name
  of one that left the folder is taken for an edit there. The same goes for a deleted file anywhere.
- **Sort again** hands a file back to the rules, with the files that belong to it. It is offered only if the file
  is still in the folder or its subfolders, and the rules would move it. In very large folders it only looks at
  the top.
- In the menu bar window, a file that Sorta moved again later is listed with the later change only.
- **History** only looks for one file of a change that can be undone, so that a long history opens fast. It looks at
  every file of a change once someone opens it. The files are listed at once, and their buttons follow.
- **History** lists what was done, not each record (`crates/sorta-app/src/history.rs`). An undo shows on the change that
  it undid. Files sorted by watching are one line for each folder and day, and undoing that line undoes each of its
  records. Finding a file goes through the names before and after each move.
- An opened change shows the folders that its files went to, closed, and a folder shows its files once it is opened.
  A change of one folder's worth of files lists them without it. A change across several folders has their names above
  their folders.

## Folders that are one thing

`sorta-core/src/guard.rs` knows folders whose files belong together: code projects, apps and libraries, virtual
machines, games and saved web pages, and other work that finds its files by where they are: Unity games, music, video,
3D and design projects, LaTeX papers, websites, git repositories without a working copy, backups and catalogs. A
single file that could have been downloaded, such as a `.blend`, only keeps a folder further in closed, or the opened
folder if it also has a folder in it. The scan doesn't go into them, so nothing in them is moved, renamed or
compared.

- In a subfolder, one `package.json` is enough, because leaving it alone does no harm. The folder that someone
  opened needs clearer signs, such as `.git`, or a `package.json` with code next to it.
- Downloads, Desktop and the like are only a project with `.git`, whatever else is in them, or one of the layouts that
  can't happen by accident. A folder with such a name further down, as in `code/music`, is also a project with a
  manifest and `src`. A home folder never is.
- Folders inside a project count too. The app offers **Sort it anyway** and remembers it in `allowed.json` until
  the folder is removed from the list. `--anyway` holds for one command. Projects further inside stay closed.
- A watched folder that becomes a project is no longer sorted.
- System folders are always refused. Undo works everywhere.

## Rules about whole folders

A rule is about files or about folders (`fit: folders`, code in `sorta-core/src/folders.rs`). Older versions don't
know that word and skip the whole rule. A folder rule takes the folders directly in the sorted folder. It can ask for
the name, the total size, how long since anything inside arrived or changed, the files inside (mostly, all, some or none
of a type, or one with a name: `mostly`, `only_has`, `has_type`, `has_no_type`, `has_name`), and whether it is empty (`empty`: no file in it,
hidden ones count, empty folders inside don't). The
folder is moved, renamed or trashed as one piece, and only within one disk.

A mistake here costs a whole folder, so the folder is read all the way through, and it stays when it is, or holds:

- a project, an app or another of the folders that are one thing, or a folder with rules of its own,
- an unfinished download, an open document's lock file, a file that is only in the cloud, another disk, or a file
  on the never-touch list,
- anything that can't be read, or more than 100,000 files.

System folders, home folders and their Documents, Desktop and so on, cloud storage folders, watched folders and
folders that a rule fills stay too. It is read again just before it moves, and stays if anything in it changed.
Watching doesn't move folders, because a folder that is being filled looks finished between two files. It only sorts
files that are directly in the watched folder, so it doesn't take files out of a folder that waits to be moved.

The order of rules counts between folder rules and file rules that look into subfolders:

- A file rule above the folder rule takes its files first, and then the rest of the folder moves. The files move
  before the folder, and Undo puts the folder back before them. If one of them can't leave, the folder stays.
- A file rule below takes nothing out of a folder that the folder rule wants, also when the folder has to stay, such
  as for an unfinished download or a file that changed after the preview.
- A rule that is off or doesn't fit holds nothing back, and neither does it for a folder that no folder rule may
  take, such as one that rules fill.

## Finder tags

Only on a Mac (`HAS_TAGS`). A rule can ask for a tag, or for no tag of that name (`tag: [Red, not(Old)]`), and can
add tags (`add_tag`), with or without moving. Tags that are already there are kept, and Undo takes off only what was
added. Elsewhere a rule that asks for a tag takes nothing, and the app doesn't show tags.

## Files that are always left alone

Some files are left where they are by every way of moving or renaming, and no rule can ask for them:

- Hidden files, and on Windows and macOS those the system hides.
- Unfinished downloads and temporary files, by ending (`UNFINISHED` in `ignore.rs`), and a file or folder that has
  one of these next to it, such as `film.iso` next to `film.iso.aria2`.
- Backups, autosaves and locks of open documents (`IN_USE` in `ignore.rs`, and `~$` names).
- What the system, network drives and other programs keep in folders (`HOUSEKEEPING` in `guard.rs`).
- Files that are only in the cloud, links and aliases.

They aren't written into the rules file, so every folder gets them, and **Never touch** holds only the user's own.

Some folders can't be sorted at all: the system's, the ones that run or trust what is in them (`places.rs`), and
those where programs keep their settings, such as `~/.config` and `AppData`. Rules that are inside a folder and came
with a download are read as switched off (`Sorta::config`). This relies on the mark that browsers and unzip tools
leave, which many Linux tools don't.

## Files that belong together

`sorta-core/src/together.rs` finds the file that others follow, by name: the photo of a Live Photo, the JPEG of a RAW
photo, the film of its subtitles. The rules decide for that file only, and the others go with it, also when it
gets a new name. A plan has all of them or none.

- A `.mov` follows a `.jpg` only if a camera named them, because any film can have a poster of that name.
- The files of a map layer follow its `.shp`, and `.r00` or `.z01` follow the `.rar` or `.zip`. None of them is ever
  taken for an extra copy while that file is there.
- A rule that trashes JPEGs takes only the JPEG, and leaves the RAW photo and its notes. Other pairs go together.
- While watching, none of them moves until all that are there are complete.
- `sorta move` does exactly what the list says.

A file that another one in the folder names stays, and so does the one that names it: saved web pages, `.m3u`
playlists, `.cue` sheets and links in the folder (`linked.rs`). Links from elsewhere on the disk can't be found
without reading the whole disk, so those still break when their file moves.

## Watching

Files that were there when watching started are left for the user. New ones are sorted by rule once
they are complete. Unfinished downloads wait, and a file the user puts back stays put. While watching
is off, new files are left alone too.

- The system says when something changes (`notices.rs`): FSEvents on a Mac, inotify on Linux and
  ReadDirectoryChangesW on Windows. Sorta also checks the folder's own time, every 15 seconds, or
  every 3 if the system missed a change, as it does on network drives.
- A file has to stay the same for five seconds. One second is enough if it just got its name by a rename,
  or on Linux if a program just closed it, because browsers download to another name first. It isn't less,
  because browsers note where a file came from after the rename, and rules can ask for that. On Windows
  a file also waits while a program has it open to write.
- A rule can ask that a file is older than a time, or not opened for one, down to minutes. A new file that is too
  new for a rule is looked at again when it is old enough. There is no wait for all files: up to v0.11.1 Settings
  had one, and the app adds it to the rules of the folders when it starts.
- On Windows the system is only asked about folders on the drive with Sorta's data. Listening keeps
  a folder open, and then an external drive can't be ejected.
- Files that were there are known by name, not by inode. Many apps save a file as a new one, and some
  disks number their files again each time they are connected.
- When 20 or more files arrive together, those that are complete wait for the others, but for half a minute at
  most. So a folder's worth of files becomes one change with one undo.
- A file that can't be moved is tried again after 5 seconds, then 10, 20 and so on up to ten minutes. It is
  tried alone, so it doesn't hold up the rest.
- Each folder has a thread of its own. If a folder can't be read, the app says so where the switch
  is and in the menu bar, and carries on by itself when it can.

Every ten minutes it also looks for files that became old enough for a rule. In the folders that rules
fill, it only touches files that Sorta put there.

A click on the menu bar icon (with either button on a Mac) opens a window with today's arrivals, one line each,
and one switch for watching. A line says where the file is. Pointing at it, or reaching it with the keyboard,
shows the time and Undo instead. Quit is in the ⋯ menu. Each folder has its own switch on its page.
On a Mac the ⋯ menu is the system's own and the buttons are a light tint, so
nothing solid sits on the glass. The arrivals come from the history: records of watched files
say `arrivals`. On a Mac the window is Liquid Glass, or the older see-through material before macOS
26. It is solid on Windows and Linux. Linux doesn't tell an app where its icon is, so there it is a
normal window, and the icon's menu also lists it. On Windows and Linux the right button opens a short menu with Open and
Quit, as other icons there do.

A known file that gets a new name stays known, so it isn't sorted. **Sort renamed files** in Settings turns that off.
It is the one choice from the edge-case audit that two people could want either way.

## Files that are dropped on Sorta

`crates/sorta-app/src/dropped.rs` sorts them at once, without a preview, because dropping them there asks for it.
`sorta-core/src/dropped.rs` makes a plan for just these files.

- A file goes by the rules of the closest folder in the list that it is in, and stays in that folder. A file from
  anywhere else goes into the one that **Settings** names, which is Downloads unless someone chose another.
- The plan for files from elsewhere starts at the folder that holds both, such as the home folder, and `into`
  says which folder below it they go to. So undo, recovery and the checks are the same as for any other plan.
- Files on another disk stay, because moving them would be a copy and a deletion. Files in projects, apps and
  system folders stay too. Whatever stays is named with the reason.
- A folder isn't sorted. It opens, with the preview that shows what would move. A project isn't opened.
- One drop is one change with one undo, however many files it has. Drops wait for each other.
- Only a Mac tells an app about files that are dropped on its icon. On Linux the window with today's files takes
  them. On Windows that window closes before anyone gets there, so files go on Sorta's own window.
- Sorta's own window takes files too, and says what happened with an **Undo** of its own on whatever page it is.
  It opens a folder instead of sorting it. During the setup, and before any folder is open, a file opens its
  folder.

The icon hops once when files were sorted, and not again while more keep arriving within ten seconds. During
something longer its rows fill up one by one. Linux only gets the second, because it sends each picture to another
program. With reduced motion the icon doesn't hop.

## Messages

`crates/sorta-app/src/view/messages.rs` has everything the app says, in one place. `finished.rs` puts what
just happened into words.

- A result is a toast over the list, so nothing moves for it. It goes after 8 seconds, but not while the
  pointer or the keyboard is on it. ⌘Z still undoes the change after that, and so does History.
- A toast with something to read or decide stays until it is closed: a file that stayed, or an error.
- For a minute, news from watching doesn't replace a result, so its **Undo** doesn't change under the pointer.
- Files drop into its folder once, when it appears. With reduced motion they don't move.
- Problems that last, such as a folder that can't be watched, are lines above the bottom row, with what helps.
  If there is nothing else to show, they are in the middle of the page.
- The bottom row has the choices for the folder and the button, or the progress. It doesn't change for a message.

## Going back in time

The button on a folder's page with a clock that goes back (⌘Y) opens a slider over the sorts that Sorta made there. It shows the
folder as it was, and puts it back that way. The engine is `sorta-core/src/rewind.rs`, the page is
`sorta-app/src/back.rs` and `view/back.rs`.

- It only takes back Sorta's own moves, newest first, through the same plan as Undo. Files that arrived since
  stay where they are.
- Only the files that the chosen moment is about are drawn: those that go back, then below them, dashed, those
  that can't, with the reason once above them. The others are one line, such as "18 files stay as they are".
- What doesn't fit is behind "26 more", which lists every file below the folder it comes from, as History does.
  The list's lines are only made for what is on screen, so it takes thousands.
- The preview runs those plans on a copy of the disk's names held in memory, so it follows the same rules as
  Undo: a file that was deleted or moved since, or whose old name is taken, can't go back.
  An edited file goes back with its edits.
- Nothing on disk moves while the slider is dragged. **Put files back** does it, as one job.
- One stop on the slider is one sort. The files that watching sorted on one day are one stop together.
- Stops are evenly spaced, so a busy week a year ago is as easy to reach as this morning.
- One pass over the history gives every stop, so dragging doesn't read the disk. 11,000 files over 1,000
  changes take about 0.2 s to read once, and about 1.4 s to put back.
- **Undo** on the message afterwards does the moves again (`redo_plan`). Copies aren't made again, and files
  that the undo took out of the Trash stay out.
- With reduced motion the files don't glide. Arrows, Home, End and Escape work the slider and the page.

## The show after a change

After every sort, small pictures of the files come in from the right and go into the folders of the list, which open to
catch them. Extra copies slide into the file that is kept. New names take the place of
the old ones, line by line. Then lines that are done fade, and the others glide to where the new list has them.
`crates/sorta-app/src/show.rs` works out where everything is at a moment, and `view/show.rs` draws it.

- It starts when the files have changed, with only files that really did, so nothing waits for it. The toast with
  **Undo** is there from the start. A press on the show, another change, or another page ends it.
- It draws the lines where they were, also in a scrolled list, over the new list. That stays hidden until the lines are
  in the same places as its own, so nothing jumps. If reading the folder again takes long, the lines wait for a second
  and then the page goes on without them.
- Files pass the names in the space between two lines, never over the words: that looked messy.
- Files that only drop in from right above their folder were tried too. They were so small and quick that it looked like
  a glitch, so files keep their size on the way and take 0.4 seconds.
- Only lines on screen are in it, and at most four files for each folder, so it takes less than 1.3 seconds for any
  number of files.
- It uses the folders and pictures of the list, at their size there. Large glossy folders flying over the list looked
  out of place.
- After **Undo** it is played backwards, over the new list: the files come out of their folders, and lines that are
  open get theirs back. It starts once that list has its place on the page.
- With reduced motion there is none.

## The sidebar and Settings

The sidebar has **All folders**, then the folders under a **Folders** heading with a + that adds one, and at its end
**History** and **Settings**. Someone without folders gets an **Add folder…** line in place of the heading's +.

Rules belong to a folder and are reached from it: the **Rules** button above its files, or on its line in All
folders. The folder stays selected on its rules, and pressing it leads back to its files.

On a Mac, Settings open in a window of their own (`settings_window.rs`), with the usual keys, ⌘, to open and ⌘W to
close. It looks like Sorta's window: the sections in a sidebar, one at a time beside it.

The sections are General, Appearance, Integrations (the skill for agents and the `sorta` command) and About. About
has the version, updates and the links that leave the app. Windows and Linux keep them on a page, as their own apps do. Pictures and tests draw the page everywhere.

## Things to look at

Folders, files and the well-known folders in the sidebar are drawn as objects in the style of the website, in
`view/drawings.rs` and `view/objects.rs`. Files have colors of their own, and the folders of the list are in the accent color, both the same in the light and dark looks. The
layout stays as calm as it was: buttons, settings and the rule builder are plain.

- A folder of the sidebar starts with the object that its name suggests, as an outline like the other icons there. A
  right-click on it opens a menu, whose **Change icon** offers others and a line color, saved with the folder. Without a color an icon is
  neutral. **Appearance** in Settings chooses light or dark instead of the system's. The picker is
  searched by each icon's name and words (`objects::CHOICES`), in the app's language or in English.
- The accent color, also in **Appearance**, is Sorta's blue, one of five others or the system's (`view/accent.rs`). It
  colors what is on, picked or marked, and the drawn folders and the drawings of empty pages, each blue in them as
  much lighter or darker as before. Drawn files keep their own colors, and so do the folders of the sidebar. Words in it are darkened or
  lightened until they can be read, and a tick on a light color, such as a Mac's yellow, is dark.
- **App icon** offers the stacked S in five looks (`app_icon.rs`). `assets/icons` has the drawings, and
  `scripts/icons.cjs` makes the pictures from them. The choice shows while Sorta runs. Changing the icon in the
  installed app would break its signature, and Linux ignores what a window asks for, so it isn't offered there.
- A folder in the list has more papers the more files go into it. It is open while its files are listed and under a
  dragged file, never just under the pointer.
- The folders of the sidebar are dragged into order, or moved with Alt and an arrow. The title of a folder's page
  is its path, cut in the middle when the window is narrow. A line of a file says its name, and the folder it is
  in stands quietly at the end.
- Under **All sorted** the papers can be flicked out with the pointer, or all at once with a press, and tidy
  themselves (`toy.rs`). Nothing waits for it, and with reduced motion nothing moves.
- Large titles are in Fraunces, the serif of the website (`assets/fraunces.ttf`, with its license next to it). The
  font is added at the first frame, so that the kit's own stays for everything else.

## Languages

The app speaks English, Spanish, German, French, Portuguese, Hindi, Japanese and Simplified Chinese. The English
line in the code is the key (`t!`, `tn!` and `n!` in `sorta-core/src/i18n.rs`), and `sorta-core/lang/<code>.json`
says what it becomes. A new or changed line needs all seven files: `sorta-core/tests/languages.rs` fails
otherwise. What follows `##` in a key only tells two meanings apart.

The language is the computer's, unless one is picked in Settings. Only the app picks one, so the `sorta` command,
rules files and warnings about them stay in English. So do the names of the folders that rules make. History
keeps a line in the language it was written in. The search box and ages such as "30 days" also understand the
picked language. `SORTA_LANG=de` shows a picture of the app in German. Spanish, German, French and Portuguese
give the rule builder a wider panel, for their longer words.

## Looking at files

`crates/sorta-app/src/pictures.rs` makes the small pictures. Only lines that are drawn ask for one, three
threads make them with the newest wish first, and wishes for lines that scrolled away are dropped. So a
folder with thousands of files costs no more than what is on screen. After a new plan, only files whose
size or date changed are drawn again.

`crates/sorta-thumbnail` asks macOS (Quick Look) and Windows (the Shell) for what Finder and Explorer
would show. It is a crate of its own because the app forbids `unsafe`. On Linux, Rune draws the images it
knows, up to a limit. A file that isn't on this computer is never read. Whatever is wrong with a file, it
only costs its picture, and an icon for its kind is there instead.

Space opens Quick Look on a Mac. Windows and Linux have nothing like it for other programs, so there the
app shows a larger picture itself.

## Another folder by hand

A file that is dragged to another folder, or sent there from its menu, is in `Request.folders`, by the file
that leads its set. The plan is then made again, so names that are taken, files that belong together and
undo work as for any other move. The choice comes before the rules, also before one that moves to the
Trash, but keeps the new name that a rule gives. If the file can't go there, the list stays as it was, and
a message says why.

Choices count for one move. They are forgotten when the file has moved or another folder is opened, and
nothing is learned from them. ⌘Z takes back the last choice before it undoes a move.

## Selecting several files

A click selects the line of a file, ⌘-click or Ctrl-click adds or removes one, and Shift-click selects a range.
Shift with the arrow keys does the same from the keyboard, and Escape or a plain arrow lets go. Selecting is not
ticking: the boxes still say what the button moves.

Selected lines next to each other show as one block.

Dragging a selected file takes the selection with it, and so does its menu. It is one choice, so ⌘Z takes all of
it back, and if one of the files can't go there, none of them do. Only files on screen count, so one in a closed
group stays where it is. A file outside the selection is dragged, or gets a menu, on its own.

## The menu of a file

**Preview**, **Open**, **Show in Finder** (**Explorer**, or **file manager**) and the folders to move to. With
several files selected it only has the folders.

There is no **Never touch this file**: the file would leave the list, the way back would be the **Never touch**
box on **Rules**, and a new name would end it without a word. Nor is a rule made from a file: a file has too many
traits to guess which ones matter.

## The watching switch

Below the files of a folder, a switch says what happens to new ones: watching, not watching, paused from the menu
bar, or a folder that can't be watched now. Turning it on during a pause ends the pause for this folder only.

## All folders

With two folders or more, **All folders** is the first item of the sidebar. It lists what is waiting in every
folder, grouped by folder, with one button that moves it all. Every folder keeps its own plan and goes by its own
rules, which its line leads to. There is no **Save as rule** and no watching switch there, as both belong to one folder.

- A folder inside another one in the sidebar owns its files: no file is in the list twice.
- Each folder starts with a drawn folder with its sidebar symbol on the front, gray or in the color picked for it. Blue
  folders are only the ones that files move to. The sidebar keeps its outlines.
- A folder with no rules yet asks for them, and one that can't be read says why. Neither holds the others back.
- The search above looks through all of them, and names say which folder a file is in. A folder to move to that is
  given by name is made inside the folder each file is in.
- Extra copies are compared across folders. Copies in different folders are never picked by themselves: the user
  says which folder keeps them, or picks them one by one.
- One press is one **Undo** and one line in History. Each folder still has its own record, and they share a `batch`.
  A folder that can't be reached stays as it is, the others go back, and Sorta says what is missing. A change that
  was interrupted is picked up folder by folder, as any other.
- **Stop** keeps what was already done, which **Undo** takes back.

The code is in `sorta-core/src/across.rs`, `sorta-app/src/all.rs` and `view/all.rs`.

## The right-click menu of folders

**Sort with Sorta** starts the app with `--sort <folder>`, or sends that to the app that is open
(`crates/sorta-app/src/right_click.rs`). The folder joins the list without being watched, and protected
folders are refused as always. If files are being moved, it opens after that.

- On a Mac it is a Service in the app's `Info.plist`, which `scripts/package.sh` adds. Unlike a Finder
  extension, it needs no Apple certificate. macOS decides whether it is in the menu itself or under
  **Services** or **Quick Actions**, and has the switch for it.
- On Windows it is in the registry of the user. The first page of the menu in Windows 11 only takes apps with
  a certificate, so it is under **Show more options**. The setup program's cleanup removes it.
- On Linux it is a file for each file manager that is installed. GNOME's Files and Caja have it under
  **Scripts**. There is no `inode/directory` in the app's desktop entry, because some desktops would then open
  every folder with Sorta.

The app writes the entry again at each start, because it may have moved. **Right-click menu** in Settings turns
it off on Windows and Linux.

## The keyboard

`crates/sorta-app/src/shortcuts.rs` has every shortcut in one place. The menus and the list in Settings
are made from it. Shortcuts do nothing while a dialog is open, and undo is left to a text field that
has the focus. Holding the keys down counts once, because after a move the files that were left out
are checked again.

The list is one stop for Tab, and the arrow keys go from line to line. Return ticks a file, Space shows it,
and ⇧⌘M opens the menu of the file.

⌘Q belongs to **Close to Menu Bar**, because quitting would also stop the watching. On a Mac that leaves
the system's **Quit Sorta** without keys, but it still quits, as do logging out, the Dock and the **Quit**
at the menu bar icon. If there is no icon to come back from, ⌘Q quits too. On Windows and Linux the keys are Ctrl+W,
and Ctrl+Q does the same.

## What each system expects

On Windows the window has one bar in the app's color (`rune::Titlebar`), with Sorta's icon and name and the buttons Rune
draws, instead of the system's title bar and a menu strip that stays white in the dark. The menus' commands keep their
keys. A Mac keeps its menu bar, with Help and Enter Full Screen in it. Linux puts the menus in the desktop's panel where
there is one.

`theme()` follows the system: stronger lines and text for more contrast, the colors of a Windows contrast theme, and the
system's text size (`Kit::with_text_scale`; a Mac reports none). F1 opens the help page on Windows and Linux.

## Sorting by typing

⌘K (Ctrl+K) opens a bar over the window, on any page. What is typed there is read by the same `sentence.rs` as the
search of the rule builder, so there is no second way to read words and no model. The bar turns it into a rule that
is never saved, shows what `Sorta::plan_once` would do, and Return applies that plan like any other change, so it is
in History and can be undone.

Under the words are their parts, in the order where to look, which files, what happens to them. The files are listed
under the folder they are in and the folder they go to, such as `Downloads → Downloads/Work`, so that each line only says what
else happens to it, such as a new name. The button says where to when it is one place. Whenever Return would do
nothing, the bar says why.

It looks in every folder of the sidebar, unless the words name the ones to look in: `PDFs in Downloads to Work`,
`screenshots on my desktop to Trash`, `PDFs except in Work to Documents`. A folder right inside one of them can be
named too. Over an open folder the bar starts with `In Downloads, ` typed already, which can be seen and deleted. A
folder that is named later in the words counts instead of that one. Naming a folder doesn't add the folders inside
it: `including subfolders` does, and those that are in the sidebar themselves keep their files.

- `in Work` is where to look. After `put`, `save` and the like it is where files go, unless the words also say `to`.
- `to Work` goes to the folder of the sidebar with that name, and otherwise to one of that name inside the folder the
  files are in. A folder that is named and has a `Work` inside it already uses that one. `~/Documents/Work` always
  means itself.
- `in Recipts to Work`, with no such folder, does nothing and says so.
- Words that mean nothing else are looked for in names: `invoices to Bills` takes files with `invoice` in their name,
  and the bar says so below the field. It can only take fewer files. Next to `or`, and for words such as `old` and
  `big` that say something Sorta can't measure, it does nothing instead. The rule builder doesn't do this, because a
  rule is kept.

Words that only say which files, such as `PDFs over 50 MB`, list them. Nothing can be ticked or moved until
the words also say what happens.

Nothing is guessed. Return does nothing while a word isn't understood, while the words don't say which files
and what happens to them, or while the plan is still on its way. A command is never run from the bar.
**Keep as a rule** opens the rule in the builder, where it is saved or not. It is offered while the files are all
in one folder of the sidebar.

On several folders, each is planned by itself and keeps its files to itself, also when one is inside another. One
press moves them all and one Undo takes them back.

The bar has no box around its field, only the cursor. Other fields with a box get a neutral border while someone types
(`Quiet` in `view/mod.rs`), so the accent color stays with what the keyboard is on.

### From any app

A shortcut (Ctrl+Option+K, or Ctrl+Alt+K) opens the same bar in a window of its own (`global.rs`). It starts empty. Sorta's window stays closed. The window is as tall as what is in it, which is measured from what was
laid out, not guessed. Dragging it by any place that isn't a control moves it. It closes on Escape or a click
elsewhere, and after Return it says what it did, with Undo. Settings changes the shortcut or turns it off
(Backspace). If another app has the keys, Settings says so there. Before there is a folder to sort, the keys open
Sorta's window.

On a Mac the window is the system's glass, tinted with the bar's own color, and gray words are see-through text color, so
that they stay readable over any window. The ⌘K bar in Sorta's window is frosted to look the same,
and so is the card that opens from a part of the sentence in either. All of these are solid on
Windows and Linux, and when someone turned transparency off.

A Mac needs no permission for this. On Wayland it goes through the desktop's portal: the desktop may ask first or
pick other keys, and some desktops can't do it, which Settings says.

## The command

Everything is a rule here too. `do`, `rules add`, `rules edit` and `templates add` take the same flags (`rule.rs`),
one for each condition and action in the app, and the lists print rules with those flags and, in JSON, the same names.
So there are no commands of their own for renaming or extra copies: `do` with a new name or `--extra-copy` is that.

The app owns watching and the list of folders, and only the app writes `app.json`:

- `sorta watch DIR` starts the app, or a second copy that hands its arguments to the one that runs, with `--watch DIR`.
  Then it waits until `app.json` says so. The app notes its own path there (`program`) so that it can be found.
- A folder that gets rules from the command goes into the list `added` in Sorta's data folder. The app takes it from
  there and shows the folder. Saving rules doesn't watch anything, and the command says so each time.

`sorta say WORDS` does what the ⌘K bar does. The crate `sorta-words` reads the words, finds the folders they name and
plans each folder, for the bar and the command alike. The words are read in the app's language and English; what the
command says is English. In JSON it answers `unclear`, `found` or `preview`, and a preview has a token for each
folder. `sorta apply` takes several tokens and makes them one change in History.

### The Raycast extension

`raycast/` is an extension for Raycast that only runs the command with `--json`: `say` and `apply` for **Sort Files**,
`watch`, `unwatch` and `sort` for **Sorted Folders**, `history` and `undo` for **Undo Sorting**. It reads no words and
decides nothing about files itself. What Return does is the preview on screen, by its tokens, and until the answer for
the words in the field is there Return does nothing. It finds the command through `program` in `app.json`, or where the
installers put it. `npm run dev` in that folder adds it to Raycast, and `npm run publish` sends it to Raycast's store.

## A new folder and the first launch

- A folder has no rules until someone gives it some. The app asks about a folder that has no rules file of its own:
  every template with a name is one way to sort it, and **Start empty** writes a rules file without rules, so that it
  isn't asked again. Someone without templates has nothing to pick from, so the page says **No rules yet** and offers
  **New rule**, as it does for a folder that has neither rules nor files to list. No list is shown before the
  answer, and nothing can move.
- The setup is four steps: hello, what else Sorta does, the agent skill and the first folder. From hello one can
  practice first (`lesson.rs`): sort made-up files, take it back, turn watching on and make a rule. The app swaps in
  a `Sorta` of its own, below `practice` in Sorta's data folder, with its own settings, rules, templates and history,
  and swaps the user's back afterwards. While it does, there is one folder and nowhere else to go, no folder is
  watched anew, and files dropped on the menu bar icon wait.
- No watcher runs for the practice folder. Turning watching on there lets a new file drop in, which is then sorted
  as watching would (`App::deliver`).
- The pictures that move (`view/intro.rs`) are drawn from the time since their page opened. With reduced motion they
  show one still moment.

## The skill for agents

The app writes nothing into an agent's folders. **Copy setup prompt**, in Settings and in the setup, copies a few
lines that any agent can follow: run `sorta skill` and save what it prints. It also installs the `sorta`
command if it is missing.

The skill, `crates/sorta-cli/src/skill.txt`, only says when to use Sorta and to run `sorta guide` first. A saved
skill is never changed again, so everything that can change goes in the guide, which comes with the command.

An earlier Sorta added the skill itself. Settings shows the folders that have one, with **Remove**.

## Updates

The app asks GitHub for the latest release 15 seconds after it starts, and every six hours. It downloads
the same file as the install scripts, over HTTPS only, and compares it with the checksum in the release.
That is as safe as the install scripts: it trusts whoever can publish a release. Releases aren't signed
with a key of their own.

1. The new version is unpacked in a hidden folder next to the app and its command is run once, to see that
   it works on this computer. `update.json`, with the app's settings, says that it is ready.
2. The next time the app starts, it swaps the two folders before it opens anything, and goes on as the new
   version. If that fails, the old one stays, and this version isn't tried again by itself.
3. Windows can't replace a program that runs. There, a copy of the `sorta` command runs the setup program
   and then starts the app again.

The `sorta` command is replaced with the app, because it is part of it. Copies of it elsewhere follow the
next time the app starts, or right away with `sorta update`. The `.deb` and builds from source don't
update themselves.

A Mac remembers that Sorta may open Downloads or Desktop by how the app is signed. There is no Apple
certificate, so releases are signed with one of our own, made once by `scripts/make-certificate.sh` and
kept in the repository's secrets. All versions then count as the same app. Without the secrets, as in a
build from source, the app is signed ad hoc and a Mac asks again after each update. A new or lost
certificate makes it ask everyone once more. It does nothing about the warning on a downloaded copy.

`scripts/try-update.sh` does all this for real, on the three systems. Run it with the Update workflow
before a release that changes how updates work: a broken updater can't be repaired by an update.

## Rune

Rune is young and its API changes, so `Cargo.toml` pins one commit. Upgrade it in a commit of its
own, together with `RUNE_REV` in `.github/workflows/package.yml`. Only `sorta-app` uses it.
