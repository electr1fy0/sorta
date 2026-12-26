# Changes

## Unreleased

### Fixed

- Switching folders no longer draws both file lists on top of each other or carries over the previous scroll position.
- On a Mac, files with names such as `Café.txt` and `ガ.txt` on a FAT disk can be moved, renamed, sent to the Trash and put back.
- When a different folder takes a watched folder's place, Sorta leaves its existing files alone if the disk reports a different creation time.
- On a Mac, watched folders wait for programs that still have a file open for writing, even during a long pause.
- Long lists of Finder tags no longer cause Sorta to hang. Adding or removing many tags at once is faster.
- "from PDFs" and "from photos" are no longer read as a website called `pdfs` or `photos`.
- Typed words such as `borrar todo excepto pdfs y lo de hoy` keep today's files too, instead of trashing them.
- Of two ages or sizes, the narrower one counts. "older than a year but not from last month" trashed files that were only a month old.
- Typed words such as `mover a Trabajo todas las fotos`, `nach Archiv alle PDFs` or `a Trabajo por favor` name the folder `Trabajo` or `Archiv`, and keep the kind of file. Before, the rest was part of the folder's name, and every file of that age went there.
- A Japanese or Chinese name isn't cut at a particle any more, so `はがき` no longer means every name with `き`, and a folder that is there is meant whole.
- `把PDF留下，其他删掉`, `除了发票外删除` and Hindi `बिल छोड़कर` no longer put the files to keep in the Trash.
- Chinese, Japanese, Hindi and full-width numbers such as `三十天`, `३०` and `１．５ＧＢ` are read whole.
- "except what I need" and "except files I made" are not understood, instead of leaving out only files with `need` or `made` in their name. In the bar, "trash non PDFs", "undo trash PDFs" and "should I delete PDFs?" no longer trash PDFs that have `non`, `undo` or `should` in their name.
- "trash all but 3 files" is not understood, instead of trashing every file without a 3 in its name.
- `trash PDFs without “invoice” in the name` and `without invoice or receipt in the name` keep those files, instead of looking for the quotes or the `or` in the name and trashing them. `not named work` is about names, and no longer about the Work folder.
- When a file can't be taken off its disk after it was copied to another one, the reason says where the copy is.
- "keep PDFs and trash the rest" leaves the PDFs, instead of trashing them with everything else.
- On a Mac, system folders reached as `/System/Volumes/Data/…` are refused like the usual spelling, and so is
  `/private/var/db`.
- On a Mac, a file with very many Finder tags keeps them when a rule adds one.
- **Never touch** and playlists work for names with accents, however a file's name writes them.
- On a Mac, moving a locked file to another disk no longer leaves a hidden, locked copy there.
- Typed Spanish, German, French and Portuguese: words such as `sin abrir`, `ohne Tags` or `sauf ceux d'aujourd'hui` no longer become names to leave out, which trashed the wrong files. `supprime pas` and `lösche nicht die PDFs` are refused, `sin factura ni recibo en el nombre` leaves out both, and more ways to say except, sizes and ages are read.
- Watching no longer moves half of a video that yt-dlp still has to put together.
- A file that a program writes in place, with its whole size reserved first, waits as long as one that grows.
- A file that says it changed in the future can still become old enough for a rule.
- Watched folders that copy, rename or zip into each other no longer do it over and over.
- A rule can compress into a zip in another folder outside your home folder, such as on another disk.
- The practice in the first-time setup opens its made-up files again, instead of saying "This is Sorta's own folder". It has done that since 0.13.0.
- A watched folder sorts files that a crash left behind, or that Recover put back, instead of leaving them for good
  as if you had put them back yourself.
- `sorta --yes … --dry-run` changes nothing and says the two don't go together, also with one before the command and one after.
- `sorta say … --in DIR` with "except in" keeps to that folder instead of looking in every folder.
- Typed words such as `in Downloads except Work` leave out the `Work` inside Downloads, not only a sidebar folder of that name that isn't looked in.
- Typed words such as `to Work, please` no longer make a folder called `Work,` with the comma.
- `to work/2025` goes into the `Work` inside the folder that is named, and `in Documents/Work to Work` to the `Work` of the sidebar.
- Taking out or changing a part of typed words keeps the rest: `copy` doesn't become a move, `except` still counts for what comes after, and a chosen folder called `Trash` or `Pictures by month` stays that folder.
- Tab in the rule builder finishes a folder called `Trash` or `Pictures by month` as that folder, in quotes, not as the Trash or a folder for each month.
- The bar over an open folder names it so that no other folder of the sidebar is meant, also one whose name differs only in capitals.

## Unreleased

Fixes from a second full audit.

### Fixed

- Adding files to a zip of your own keeps its encrypted files and links as they are.
- Files with very long names can go to the Trash on Linux, and a new name that is too long for the disk is shortened.
- A watched folder leaves a file whose name you put back, also when you rename it next.
- Undo and going back leave a new folder that only has the old folder's name, and keep track of files in a moved folder.
- Playlist songs with `#` in their name stay held, and `**/x/**` in Never touch reaches any depth.
- Cleaning and replacing keep words and letters whole, and a year at the end of a name stays when two folders share it.
- Typed sentences keep Chinese and Japanese folder names whole, and read more sizes, dates and times. A Hindi "last week" can't reach the Trash.
- A zip entry that was swapped can't be unpacked without limit, and a command's error log is private.
- "All of them", Undo after "Sort again", long copied folders and empty templates behave in the app.
- `sorta say --anyway` works, `rules open --dry-run` writes nothing, and `rules list` says which rules do nothing.
- A picture with two pages or two images under another name is no longer converted as one.
- History written before 0.7.0 shows its dates.
- A folder Sorta may not read is said plainly, long messages wrap, and a narrow rule editor no longer points the wrong way.
- Installing on Linux works when the data folder has `&`, `|` or `\` in its path.

## 0.21.0

The drawn folders take your accent color, and a folder's rules have a way back.

### Added

- A way back from a folder's rules: an arrow at the top (⌘[ on a Mac, Alt+Left elsewhere) returns to the folder, or to where you came from, and the folder's name in the title opens it.

### Changed

- Drawn folders, and the drawings of empty pages, take the accent color.

## 0.20.0

A calmer sidebar, going back in time that stays readable with many files, long names you can still tell apart, and Sorta follows more of what Windows, Linux and Mac apps do. Many fixes make moving, undoing and recovering files safer.

### Changed

- The sidebar is calmer. A + beside **Folders** adds one, and rules are reached from their folder, which stays selected while you look at them. All folders has a Rules button on each folder's line.
- On a Mac, Settings open in a window of their own.
- Settings has an About section with the version, updates, help, what's new, a way to report a problem, the website and the source code. "AI agents and terminal" is now "Integrations".
- On Windows, one bar in Sorta's own color, with its icon and name, replaces the system's title bar and the File and View menus. The bar follows the dark theme.
- On Windows, right-clicking the tray icon opens a menu with **Open Sorta** and **Quit Sorta**.
- Right-clicking a folder in the sidebar opens a menu: **Change icon**, show the folder, or **Remove** it.
- **Ctrl+W** closes the window on Windows and Linux. **Ctrl+Q** still does.
- Sorta follows the system's contrast setting, including Windows contrast themes, and its text size on Windows and Linux.
- **Settings > About** links to the guide, and **F1** opens it on Windows and Linux. A Mac has a Help menu, and **Enter Full Screen** in View.
- Long file names beside a group, and in the title of a History entry, are shortened in the middle, so how they start and end still shows.
- Going back in time draws only the files that go back and those that can't, with the reason once above them, and counts the rest in one line. "N more" opens every file below the folder it comes from.

### Fixed

- A rule that removes a tag or converts also does so for a file that already has its new name.
- A rule with an empty list of ages is skipped, so it doesn't take files of every age.
- Recovering an interrupted compression keeps the zip's copy when another file has the original's name.
- History keeps "the" in a folder's name, and shows the Trash without an article in every language.
- Changing a "Never touch" entry that has a comma keeps it as one entry.
- Previews in "All folders" show their pictures as they arrive, and a preview in a very low window keeps a valid size.
- The install script copes with a download that is retried. Raycast's Undo no longer closes two screens, and shows the folder that failed.
- Typed rules for the Trash refuse "last month", "this week" and the like, as they already did "yesterday": a rule only knows "newer than a month", which takes recent files too.
- Recovering a swap or a change of capitals that also made a copy elsewhere puts the files back.
- A picture that is saved over while it is converted stays, and isn't moved to the Trash.
- When a file is copied to another disk and the original can't be removed, the reason says where the copy is.
- A file that stays open for a while no longer makes watching wait longer and longer for it.
- Reading a renamed folder's history can't overwrite a change that is being made at that moment.
- Turning off or deleting a rule that is already gone no longer crashes the app, and new names can be unticked one by one.
- "Install the command" on a Mac adds its line to `~/.zprofile` without rewriting the rest of the file.
- `sorta templates use` no longer allows a template's commands by itself.
- A HEIC picture that Windows reads as empty is not converted, so the original stays.
- Updating from the command line leaves other apps alone when `sorta` is inside one.
- Reading a scan stops if Poppler or Tesseract prints far more than any page takes.
- Typed rules: "except not opened for…" and "except not named…" are no longer read the other way round. In Chinese and Japanese, half no longer counts as six.
- French, Portuguese and Hindi say 0, not 1, when nothing is picked.
- Saving rules keeps "remove a tag".
- A rule with a broken pattern that narrowed what it took is skipped, so it no longer takes more files. A rule for the Trash is also skipped when the fields of the file can't be checked.
- A rule that compresses can't write its zip into a folder that runs or trusts what is in it.
- Trying a rule with "any of them" says the same as sorting does.
- A rule that only leaves files alone, only removes a tag, or only converts can be saved in the rule builder again.
- A saved preview keeps its actions and selection IDs for a day, even if you preview the same files again. Create a fresh preview after upgrading from 0.19.0 or earlier.
- The command line rejects `--dry-run` for apply, recover and update. Recovery lists files that still need attention.
- Recovery verifies folders, generated files and Finder tag changes before reversing them. Undo keeps replacement backups and pre-existing archives. Copies and conversions from older versions stay when Sorta cannot verify them.
- When moving between disks, Sorta checks the original and the new copy again before removing the original. If they disagree, both are kept.
- All folders shows numbered names before you confirm. Changing your selection updates the names. Raycast distinguishes ZIP files, tag removal and mixed actions.
- On Mac, text recognition has a time limit. If Vision stalls, Sorta can use local Tesseract and, for PDFs, Poppler when installed. Files whose text could not be read stay out of automatic text-based changes.

## 0.19.0

Rules can leave files alone, compress them, convert pictures and remove Finder tags.

### Added

- A rule can **leave files alone**: what fits stays as it is, and the rules below don't get it, as in "leave pdfs newer than 3 days alone". Use `--leave` on the command line.
- A rule can **compress** files into a zip, such as one a year for everything older than that: "compress files older than a year into Archive/{year}". The files go to the Trash, and **Undo** brings them back and takes them out of the zip. Use `--compress`.
- A rule can **convert** HEIC, PNG, JPG, TIFF, BMP and WebP pictures to JPG or PNG. The first picture goes to the Trash, and **Undo** brings it back. You can also type it, as in "convert heic to jpg", or use `--convert jpg`. HEIC needs extra software on Windows and Linux.
- A rule can **remove a Finder tag**, as in "remove the tag Urgent from pdfs". Use `--remove-tag`.
- **History** names the rule that moved each file, and a click opens it. When one rule moved all the files of a folder, the folder's line names it once. Changes made before this don't say which rule it was.

### Changed

- **Never touch** shows each entry as a tag you can remove, with **Choose files…** and **Choose folder…** beside typing. It sits above the rules.
- An opened change in **History** shows the folders that files went to, closed, with the same blue folders as the rest of the app. Open one to see its files. A change across several folders lists them under each folder's name.
- Going back in time has its own icon, and **All folders** shows an arrow where files go.
- **New rule** on a folder without rules stands out more.
- **General** is at the top of **Settings**.

### Fixed

- Typed sentences that could take the wrong files now do what they say, or nothing moves:
  - **keep** leaves files where they are, as in **trash files, keep PDFs** or **keep PDFs, trash the rest**.
  - **do not trash**, **no borrar**, **nicht löschen** and the like no longer trash. In Chinese, **发票除外** now leaves invoices out.
  - **except invoices** also leaves out `invoice.pdf`, and **except the newest** or **except old ones** are not read as names.
  - Every way of leaving out subfolders works, and so does **except in** a folder inside one in the sidebar, also when you sort **from** it.
  - **rename to lowercase** changes the letters, **to Work please** goes to Work, **to the Bin folder** is a folder, and single quotes work like double ones.
  - Words Sorta doesn't know, such as **modified**, and amounts such as **1 year and 6 months**, are no longer looked for in names.
  - Nothing goes to the Trash by **from yesterday** or **from last year**, as a rule can't ask exactly that.
- A sentence that only copies now says to name where the files go too. Sorta copies files as it moves them.
- A watched folder sorts a new file with the name of one you deleted, also when that was its only file.
- A rule for `github.com/acme` no longer takes files from `github.com/acmecorp`.
- **Title case** and the other cases keep `McDonald's`, `iPhone` and `Q&A` whole.
- With **Any**, `sorta` and typed sentences no longer rule out two things, which took every file.
- **Stopping…** after **Cancel** is in your language.
- `sorta why` answers as `sort` does about files in subfolders, files that go with another one, and hidden files.
- `sorta move`, `say` and `apply` say which files and folders they left out, `apply --only` refuses an unknown ID, and `sorta rules list` quotes flags so a shell takes them as they are.
- **Redo** puts tags back on files.

## 0.18.0

The ⌘K bar says plainly what it will do, and large folders are faster.

### Changed

- The ⌘K bar says plainly what it will do: the files are listed under the folder they are in and the folder they go to, the button names that folder, and the parts of your words read from which files to what happens to them. When nothing can move, it says so.
- On a Mac, the card that opens from a part of a typed sentence looks more like the system's glass: clearer, rounder, with a light edge.
- The bar that opens from any app is only as tall as what is in it, and you can drag it somewhere else.
- A folder without rules says **No rules yet** and offers **New rule**, not **All sorted**. Without templates, it no longer offers something else to try.
- Previewing a large folder is about twice as fast on a Mac: 10,000 files take 0.26 s, not 0.45 s, and 40,000 take 1.1 s, not 2.2 s.
- Previewing the undo of a big change no longer slows down the more files it has: for 40,000 files it takes 0.7 s on a Mac, not 2.4 s.
- A long history is read on several threads, and sorting a few files no longer reads all of it.
- **sorta apply** takes several previews at once.

### Fixed

- The cross in the search box of the rule builder and of **History** empties it.

## 0.17.1

Typed sentences leave out everything you say to leave out, and many rare cases in sorting and undo are fixed.

### Fixed

Typed sentences:

- On a Mac, the card that opens from a part of a sentence in the ⌘K bar is frosted like the bar, not solid.
- **except pdfs and images** and **not pdfs or images** leave out all of the list. Before, only the first was left out and the rest was sorted, or put in the Trash, with the others. The same goes for **not drafts, invoices to Bills**.
- **older than a month or bigger than 1 GB** takes files that are one of the two, and **pdfs older than a month or bigger than 1 GB**, which can be meant in two ways, is no longer guessed at.
- **but newer than**, **1,000 MB**, **to Trash folder**, **except my invoices**, **named tax or named bill** and **screenshots and pdfs** do what they say.

Sorting and undo:

- Sorta tidies up after a change that a crash or a power cut stopped while it made copies. It left a half-written, hidden file, and the finished copies.
- Photos with their videos, films with their subtitles and other files that belong together stay together when one of them changes during a sort.
- On **All folders**, files with one name that go to the same place from different folders all arrive, as `report.pdf` and `report 2.pdf`. The later ones stayed.
- Names that differ only in capitals no longer stop a whole change on Linux.
- A watched folder on Linux sorts a file again that you deleted and downloaded again.
- **Undo** gives a file its old name back after a folder went to the Trash with it, and a folder goes to the Trash also when another rule took a file out of it first.
- Very long names get their number when the name is taken, and a change that moved nothing isn't in **History**.
- A folder called `.gitignore` no longer stops a sort, and a rule that names a folder inside the sorted one in full, such as `~/Downloads/Work`, works like one that says `Work`.
- Renaming with a pattern a second time changes nothing, also for names that are only a date or end in a space or a dash.

Rules and settings:

- Rules find names with accents however the computer writes them, such as `Zoë` in a name from a zip file or an older Mac.
- Rules about text read files that Excel and older programs save without Unicode, letters such as `&uuml;` in web pages, and web pages with scripts.
- One setting that Sorta can't read no longer resets all the others, and a damaged settings file is kept as `app.json.damaged`.
- A word that starts with an exclamation mark keeps it when you open and save its rule.

The `sorta` command:

- File names with control characters in them can't change what the terminal shows, and the `sorta undo` command it prints works for folders with quotes or `$` in their names.
- Folders that can't be opened are named, and `sorta recover` says what to do about files that it can't put back.

## 0.17.0

Say where to look when you type a sort, see what each word became, and pick your own color and icon.

### New

- What you type as a sentence, in the bar or in the search of a rule, is shown below in parts: which files, how old, where to. Press a part to change it, take it out or use its words as a name. Both now read the same words the same way.
- When you type a sort, name the folder to look in: **PDFs in Downloads to Work** or **screenshots on my desktop to Trash**. It works in all eight languages, also for folders inside those in the sidebar, and leaves some out with **except in Work**.
- The bar understands many more everyday words, such as **today's screenshots**, **excel files**, **copy PDFs to Backup** and **get rid of duplicates**. Other words are looked for in names, so **invoices to Bills** works, and the bar says so.
- **Accent color** in **Settings** changes the color of ticks, switches and marked words. Pick one of six, or **System** to use your computer's own.
- **App icon** in **Settings** has five versions of Sorta's icon, for the Dock on a Mac and the taskbar on Windows. In Finder and Explorer it stays blue.
- There are many more icons to pick for a folder in the sidebar, and a search to find one, in your language or in English.

### Changed

- ⌘K (Ctrl+K) and Ctrl+Option+K (Ctrl+Alt+K) now open the same bar. It looks in every folder unless you name one. Over an open folder, ⌘K starts with **In Downloads,** typed already; delete it to look everywhere. It opens on every page.
- **to Work** goes to the folder called Work in the sidebar, if there is one.
- **clean up** by itself no longer means to clean up names. Say **clean up the names**.
- On a Mac, the bar is the system's glass, unless you turned transparency off.
- No blue ring around the text you type: the ⌘K bar is only the bar, without a box in it, and other text fields get a quiet border. Buttons and rows still show a ring when you move with the keyboard.
- On **All folders**, each of your folders is drawn with its own symbol, gray or in the color you gave it, apart from the blue folders that files go to.
- The switch for watching a folder stays in place: it now comes before the words that say what happens to new files.

### Fixed

- A rule that trashes files and keeps a copy leaves a file where it is when the copy can't be made, for example because the disk is full. Before, it said so but put the file in the Trash anyway.
- Rules leave the copies that they made alone. With **Include subfolders**, they were copied again at each sort, and a rule for extra copies put them in the Trash.
- **Undo** of a sort with copies also takes away the empty folders that were made for them.
- A folder that has its own rules is left to them when the folder around it is sorted, also by a rule that includes subfolders or looks for extra copies. The preview says so.
- Files in the bar from any app no longer sometimes stay hidden on a Mac until you type more.

## 0.16.0

Type what to sort, work on all your folders at once, and look back at how a folder was.

### New

- Press ⌘K (Ctrl+K) and type what to do, such as **move last week's PDFs to Work**. You see the files, leave out any, and press Return. No rule is saved, and words that only say which files list them.
- **Ctrl+Option+K** (Ctrl+Alt+K) opens the same bar from any app, for every folder, without Sorta's window. Change it or turn it off in **Settings**.
- **All folders** in the sidebar shows what is waiting in every folder and moves it with one press, each folder by its own rules. Search, move, rename, trash and find extra copies across them, and undo it all at once.
- **Go back in time**: the clock button on a folder's page (⌘/Ctrl-Y) opens a slider that shows how the folder looked before earlier sorts, and puts it back that way. It only takes back what Sorta moved, and says which files can't return and why. **Undo** right after does the sorts again.
- Type a rule as a sentence in the search of the rule builder, such as **pdfs older than 30 days to Trash**. The words Sorta understands light up and become the rule, in all eight languages. It goes by fixed words, not by guessing.
- Drag the arrows beside an age or a size in the rule builder, and the list of files follows.
- Select several files and move them together: Shift-click a range or ⌘/Ctrl-click one at a time, then drag them or right-click for **Move to**. Shift with the arrows does it from the keyboard.
- The right-click menu of a file has **Open** and **Show in Finder** (Explorer, or file manager).

### Changed

- Watching a folder is a switch below its files that says what happens to new ones. Selected files next to each other show as one block.
- **Settings** no longer has a watch switch for each folder, and the menu bar window no longer has **Folders…**. Each folder's page has its switch. **Dropped files** is under **General**.
- **Not used for** is now part of **Age**: older than, newer than or **not opened for**. It counts the same things as before.
- The rule builder has one **Rename** action, where each line says how: a new name, clean up, replace text or letter case.
- The list in the rule builder says what will happen, such as **2 will move**. What fits but stays is in a closed **2 stay** line below, with the reason for each.
- On a Mac, the **⋯** menu of the menu bar window opens over an app in full screen. It is now a frosted menu that Sorta draws itself.

### Removed

- **Add a rule…** next to a file without a rule is gone. It filled in the file's type, which was a guess. Make rules from the search above the files or on **Rules**.
- **Try a file**, **Import** and **Export** on the Rules page, and **Delete for good** are gone, and so are `sorta rules export` and `import`. `sorta why` still says which rule takes a file. A file that you drop on **Rules** is sorted, like anywhere else in the window.

## 0.15.0

Sorta is more careful about what it touches, and faster.

### Safer

- Sorta puts nothing where files run by themselves or are trusted, such as `~/.ssh`, the folders for programs that start at login, or a `.git` folder. The rule builder says so as you type the folder, such a rule is not saved, and one you already have says so on its line.
- Folders such as `~/.ssh`, `~/.config` and `AppData` can't be sorted.
- Rules that arrive inside a downloaded folder start switched off.

### Leaves more alone

- More folders stay whole because their files belong together: Unity games, music, video, 3D and design projects, LaTeX papers, websites, more programming languages, git repositories without a working copy, notebooks, MATLAB work, pictures with labels, Hyper-V and QEMU machines, programs that run from their folder, Maven repositories, notes with attachments, backups and photo catalogs.
- A file that a saved web page, a playlist, a disc sheet or a link in the folder points at stays with it. A film's `.nfo`, poster and fan art move with the film.
- The parts of a map layer (`.shp` and the files next to it) and of an archive in pieces (`.r00`, `.z01`) move together, and are never taken for extra copies.
- Identical files next to each other are no longer picked as extra copies when that is normal there: numbered series such as animation frames, and code, settings and data files. They are listed, and you can pick them.
- Cleaning up names keeps `Catch (22)`, `Hard copy` and `Fair Copy`, keeps `final` when the plain name is taken, and no longer brings in characters that Windows refuses.
- In `.sortaignore` and in **Never touch**, `**/name` and `folder/**` work as in git, and on a Mac and Windows capitals don't matter.

### Watching and Undo

- While watching, a file that was seen to grow is left for 30 seconds, and on Linux one that a program is writing to waits. A file that you rename stays where it is.
- A new switch in **Settings**, **Sort renamed files**, off to begin with: in a watched folder, a file that you rename is sorted again.
- **Undo** still works after you rename or move the sorted folder.
- After a power cut, a move to another disk can't lose the file, and the record that **Undo** goes by stays with the moves it describes (Mac and Linux).
- One broken file in the history no longer stops sorting and **Undo**.

### Faster

- Previewing and sorting large folders is faster, and so is finding extra copies, which reads several files at once and on Apple Silicon Macs uses the processor's own help.

### Also fixed

- On a Mac, the folder names in the menu bar window stay readable in the light theme when something dark is behind it.
- `sorta why` says that a file which is only in the cloud, or is a Finder alias, is left alone.

## 0.14.0

- A rule can be about whole folders: choose **Folders** above its conditions. It goes by a folder's name, its total size, how long since anything inside changed, the files inside (mostly, all, some or none of a type, or one with a name), or whether it is empty, and the folder is moved, renamed or put in the Trash as one piece, with one **Undo**. Projects, apps, your home folders, folders that rules fill and folders with something unfinished inside stay. Folders move when you sort, not by watching. The higher rule wins between a folder rule and a file rule with **Include subfolders**. In the command it is `--folders`, with `--mostly`, `--only-has`, `--has-type`, `--has-no-type`, `--has-name` and `--empty`.
- On a Mac, a rule can look for a Finder tag, or add one without moving the file. **Undo** takes the tag off again. In the command: `--tag`, `--not-tag` and `--add-tag`.
- Sorta speaks Spanish, German, French, Portuguese, Hindi, Japanese and Simplified Chinese besides English. It takes the computer's language, and **Settings** has **Language** to pick another. Menus outside the window change the next time Sorta starts. The `sorta` command and rules files stay in English.
- Files that you drop on Sorta's window are sorted by your rules, with **Undo**, instead of opening their folder. A dropped folder still opens, and on **Rules** a file is still only tried.
- Drag the folders in the sidebar into the order you want, or move the focused one with Alt (Option on a Mac) and an arrow key.
- The keyboard now reaches everything you can press, including the choices for how to sort a new folder and the lines that open a group of files. On a sidebar folder, Command with Delete (Ctrl on Windows and Linux) takes it off the list.
- The title of a folder's page is its path, such as `~/Downloads`.
- A file in the list shows its name, with the folder it's in set apart at the end of the line.
- The small folders in the list open only while their files are listed, or when you hold a file over them, no longer when you point at them.
- The menu bar window shows **Undo** only on the file that you point at or reach with the keyboard.
- On a Mac, **Check for Updates…** is in the Sorta menu at the top of the screen.
- In a small window, the setup pages scroll instead of being cut off, the preview of a file no longer covers **Open**, and long text and folder names fit.
- On Windows, the window at the tray icon no longer has black corners.
- On a Mac, Sorta keeps your permission to open folders such as Downloads and Desktop when it updates. It asks one more time after updating to this version.
- The setup's folder page says **Choose a folder…**, not **Choose another folder…**.

## 0.13.0

- Folders no longer get rules by themselves. A new folder asks how it should be sorted: **By type**, **By month** or **Start empty**. You see your own files sorted that way, and nothing moves until you press **Move**. Folders that have rules keep them, and **Start over** now takes every rule away.
- The first launch shows what Sorta does. Files fly into their folders, you try it on made-up files (sort them, **Undo**, see a new file sorted by itself, make a rule of your own), and a page shows reading scans, renaming and clearing out copies. Each step says what to press next. Your files, rules and history are left alone. **Settings** has **Run again**.
- Removing extra copies is safer. Only clear ones are picked: copies next to the file that is kept, or named like a copy, such as `report (1).pdf`. The same file in other folders is listed under **Also in other folders**, not picked, and watched folders and saved rules leave it alone.
- A copied folder, such as `Review - Copy` next to `Review`, is one line that you remove in one go. Files in it that differ stay.
- Sorta always leaves unfinished downloads, lock files and system files alone, whatever the rules say: downloads of the common browsers and download apps, also the file that such an app keeps a note next to, backups and locks of open documents, and more of what Windows disks and network drives keep for themselves. **Never touch** is only for your own files now, and new folders start with it empty.
- The `sorta` command works like the app now. `sorta do` takes the same conditions and actions as a rule and does them once, such as `sorta do ~/Downloads --type dmg --older-than "30 days" --trash`. `sorta rules` changes, reorders and removes rules with the same flags, `sorta templates` uses templates, and `sorta watch` turns watching on and off.
- `config`, `duplicates`, `rename` and `check-ignore` are gone: they are `rules`, `do --extra-copy`, `do` with a new name, and `why`, which also says which rule takes a file. Nothing deletes files for good any more.
- A folder that gets rules from the command shows up in the app. The command says when nothing watches it, so that saving a rule isn't taken for sorting by itself.
- The folders in the sidebar have outline icons that say what they are for. Right-click one to pick another, such as a briefcase or a book, and a color for its lines. **Settings** has an **Appearance** group: Light, Dark or as the system is.
- A folder whose rules look at the text of files opens at once. Files that have to be read are under **Not read yet** and go to their folders one by one, and you can move the others without waiting. A PDF that is only nearly empty isn't taken for a scan any more, which could take a minute the first time on a Mac.
- The app has more of the website's look. Folders in the list are small blue ones with their files peeking out, which open when you point at them or hold a file over them. Files are drawn as what they are, and each well-known folder in the sidebar has its own icon. A dragged file hangs a little askew on its paper, **Undo** brings the files back out of their folders, the papers under **All sorted** can be flicked about, and large titles are in the website's serif.
- **Rules** and templates are one page. Templates are beside the rules of a folder, and the plus adds one to the folder. A template can hold several rules: press it to see them, change, reorder or remove one, add more, or rename it. Its ⋯ has **Duplicate** and **Delete**. **New template** makes one without a folder, **Save these rules as a template** keeps all rules of a folder under a name, and the bookmark on a rule adds it to a template. Two templates are ready-made: **By type** and **By month**. Each rule is drawn as what it does, such as pictures into a folder or installers into the Trash. **Try a file**, **Import**, **Export** and **Start over** are under ⋯.
- On a Mac, the icon no longer goes missing from the menu bar after **Restart to update**. Sorta now closes and opens again, instead of turning into the new version where it is. The first start after updating from 0.12.0 or earlier opens it once more by itself.
- **Advanced** is gone from the rule builder, and what was in it is where it belongs. **Include subfolders** is next to **Condition**, and **Regular expression** is below the text to replace. With two or more conditions, choose above them whether all or any have to fit. How to split a folder by date is below **Move to**. Copying and commands are at the end of the **Action** menu.
- Rules don't unzip files any more. A rule that did still moves its files, unless it was for the Trash, which is skipped.
- Click the title of a rule to name it. **Save as template** is under ⋯, and you drag rules into order on **Rules**.
- **Rename files** and **Find extra copies** are gone from above a folder's files. The search there does both: type `copies`, or add **Rename** under **Action**. So **Rules** is Cmd/Ctrl+2 now, and **History** Cmd/Ctrl+3.
- Files that only get a new name stay where they are when you leave the folder empty.
- The title inside a file can be part of the new name for any files. A file without one keeps its name.
- An update shows how far it is: in the sidebar and under **Settings** while the app downloads it, and in the terminal with `sorta update`.
- The files next to a rule scroll in wide windows. Only the first ones could be seen there.

## 0.12.0

- New condition: **Not used for**, such as `2 days`. Opening a file starts the time again, so what you are still working with stays put. A Mac notes every time you open a file. Windows and Linux don't always, and there it counts from the last change too. In a rules file it is `older_than: unused(2 days)`, and `sorta config add` has `--not-used-for`.
- Ages can be minutes and hours, such as `30 minutes` or `2 hours`.
- **Wait before sorting** is gone from Settings. If you had it on, the rules of your folders now ask for **Not used for** that long.
- The menu bar window is half as tall, with one line for each file. Point at a file for the time and **Undo**. **Folders…** and **Quit** are under ⋯.
- **Copy prompt**, in **Settings** and in the setup, takes the place of **Add** for the agent skill. Paste the prompt into any agent, and it adds the skill itself with the new `sorta skill` command. A skill that you already have keeps working, and **Remove** still takes it away.
- **Settings** is in groups, with switches. The keyboard shortcuts are behind **Show**.

## 0.11.1

- The search above the files of a folder is for doing something once, like **Rename files** and **Find extra copies**. That is the main button there now, and **Save as rule** is next to it. A rule that you add on **Rules** is still for keeping.
- Every search in the app has the same height and look, and the buttons next to one are as high.

## 0.11.0

- Making a rule starts with a search. Type `invoice`, `pdf`, `older than 30 days` or `images`, press Return, and it is a condition. Next to it is the rule as a few lines: which files, and what happens to them. The list shows your files with their new place and name while you type.
- The tabs are gone. A folder is one list, and renaming and extra copies are part of the same search as everything else. **Rename files** and **Find extra copies** above the list start it for you. They do it once, or you keep it as a rule.
- New condition: **Is an extra copy**. Such files go to the Trash or into a folder, once or whenever they turn up. Copies are listed below the file that is kept, and **Keep** next to one keeps that one instead. A rule never takes the last copy. In a rules file it is `extra_copy: true`, and `sorta config add` has `--extra-copy`. `sorta duplicates` still sets copies aside.
- Untick files to leave them out of **Do it once**, and press the pencil to type one name yourself.
- **Do it once** does what the rule says to the files that are there now, without keeping a rule. **Undo** takes it back.
- A rule can only rename files and leave them where they are. It can also replace text in names and change their letter case.
- New conditions: names that start with, end with or are something, names that match a pattern, files newer than an age, and types, websites or text that a file must not have.
- What few rules need is under **Advanced**: any condition instead of all, files in subfolders, a folder for each year, month or day, copies, unzipping, commands, the rule's name and its place among the others.
- **Include subfolders** is a choice of each rule now, under **Advanced**, and is on for the rules that you make from now on. It is gone from the page for sorting. If you had it on for a folder, its rules have it on. Rules leave files alone that are already in a folder that a rule fills, and in projects.
- `sorta config add` has `--any`, `--newer-than`, `--not-from`, `--not-text`, `--subfolders`, `--stay`, `--find`, `--replace`, `--regex` and `--case`.
- A rule can ask for a type and words in the name together, such as PDFs with "invoice" in the name. A file has to fit every line, and a comma means "or". Add a line to ask for another word as well, or for a word that must not be there. In a rules file that is `all_of`, and `sorta config add` has `--and`. Your rules mean what they did.
- `images` as a type means every image type. The same works for documents, videos, music, archives and installers.
- Subfolders for each year, month or day are a choice, instead of `Archive/{year}-{month}`. That can still be typed.
- Names in rules are built from the same pieces as before in **Rename**, without braces.
- **Name** is now called **Current name**, and **Title** says whose it is: **Document title** or **Song title**.
- The list of rules is in plain words, and shows what new names look like. Hold the pointer over a line for every type and word.
- A rule can have a name. It starts as the name of its folder, and you can type another one under **Advanced**. The lists of rules and templates show it, and so does `sorta config`. In a rules file it is `name`, and `sorta config add` has `--name`. A name changes nothing about what a rule does.
- Each rule has a switch. A rule that is off keeps its place and takes no files, so the next one that fits does. `sorta config off` and `on` do the same.
- Every folder now has its own rules, and changing them never changes another folder. There are no rules for all folders any more: each of your folders gets a copy of the ones it went by, so nothing sorts differently. `sorta config --in DIR` says which folder you mean.
- **Templates** on the page with rules has rules to pick from, for any folder. A folder gets its own copies. Press **Save as template** under **Advanced** in a rule to keep one of yours there. When you change a template, Sorta asks which of the folders that have it should change too.
- Drop a file on **Rules**, or press **Try a file**, to see which rule takes it and why the others don't. It stays where it is.
- A rule can send files anywhere, not only into folders inside the one that it sorts. Write its folder in full, such as `~/Pictures` or `/Volumes/Backup`. **Undo** brings the files back, also from another disk. While a disk isn't connected, the files stay where they are.
- Rules that look for text now find it in scans, photos of receipts and screenshots too, and in Word, Excel, PowerPoint, OpenDocument, EPUB, web pages and text files. Everything is read on your computer. On Linux, pictures and scans need the free Tesseract package.
- New names can use what is written inside a file: **Date in the text** gives the first date in it, and `{after:Invoice No}` gives what follows those words, such as `INV-204`.
- **Settings** has **Wait before sorting**: a new file in a watched folder can stay put for 1, 5 or 15 minutes, or an hour, so it doesn't leave while you are using it. Without a change it moves as soon as it is complete, as before.
- A file whose name is taken in its folder no longer stays behind. It moves as `report 2.pdf`, and nothing is replaced. The preview shows the new name first, and undo brings back the old one. `sorta move`, where you give the exact place, still skips such a file.
- Drop files on the menu bar icon on a Mac, from anywhere, and your rules sort them right away. Files that are in one of your folders stay in it. Files from anywhere else go into Downloads, or into the folder that you choose in **Settings**. On Linux, drop them on **Today's Files** instead. Windows doesn't let apps take files on their icon.
- Dropped files that no rule fits stay where they are, and Sorta says so. So do files in a project, and files on another disk. A dropped folder opens, so that you see what would move first.
- The menu bar icon hops once when new files are sorted, on Mac and Windows. When many take a while, the icon fills up.
- Ten or more files that were sorted together are one line in the menu bar window, with one **Undo**. A click shows them in **History**. Many files that arrive together in a watched folder are now sorted together too.
- Press **Move** and small pictures of your files slide into the folders in the list. Extra copies slide into the one that is kept, and new names take the place of the old ones. It takes about a second, your files have changed before it starts, and **Undo** is there all along. With reduced motion, nothing moves.
- A folder with nothing left to sort shows a small folder with everything in it.
- Files that keep their names are in one closed line below the others. Open it to see what you missed.
- Each empty page has a drawing of its own.
- Right-click a folder and choose **Sort with Sorta**. Sorta opens with the list of what would move, and nothing moves before you press **Move**. It is in Finder, in Explorer (on Windows 11 under **Show more options**), and in Files, Nemo, Caja and Dolphin on Linux. The folder joins your list, but isn't watched.
- **Settings** can run the setup from the first launch again. Your folders, rules and history stay as they are.
- **History** is a short list by day. All new files that were sorted in a folder on one day are one line, and a change with many files says where they went.
- An undo no longer adds a line of its own to **History**. The change it undid says so instead, such as "1 put back". Files that Sorta moved again later are listed with the later change only.
- Find a file in **History** by its name. Sorta says where it is now, also if you moved it or gave it another name. <kbd>⌘</kbd><kbd>F</kbd> (Ctrl+F on Windows and Linux) goes there from anywhere in the app.
- The files of a change are listed below the folders they went to. **Undo** for a single file shows when you point at it.
- A rule can also keep a copy of its files in another folder, unzip `.zip` files and run a command on each file. **Undo** takes back the copies and unzipped folders. It can't take back what a command did.
- A command runs only after you allow it on this computer, also when it comes with rules that someone gave you.
- **Export** and **Import** on the Rules page save a folder's rules to a file and add those from one. So do `sorta config export` and `import`.

## 0.10.0

- Every file in a list has a small picture, so you can tell what `IMG_2041.HEIC` is. Files without one show what kind they are. A file that is only in the cloud is never downloaded for it.
- Press <kbd>Space</kbd> or the small picture to look at a file. On a Mac that is Quick Look.
- Going to the wrong folder? Drag the file to the right one before you press **Move**. Files that belong together go along, and <kbd>⌘</kbd><kbd>Z</kbd> takes it back. It counts for this one move, and your rules stay as they are.
- The same without dragging: right-click a file, or select it and press <kbd>⌘</kbd><kbd>⇧</kbd><kbd>M</kbd> (Ctrl+Shift+M on Windows and Linux), to choose from the folders on screen and in your rules.
- **Rename** has three choices instead of seven: **Clean up**, **Replace text** and **Build a name**. Letter case is a menu in the first and the last.
- **Build a name** shows the parts of a name as pieces, such as Date and Place, instead of `{date} {place|name}`. Press a part to put it in, and again to take it out. Blocks in braces can still be typed or pasted, and turn into pieces.
- **Replace text** faintly marks what it found in each old name.
- Messages have no coloured boxes any more. What just happened is a small note over the list, with **Undo**, and it goes away by itself after a few seconds. The list no longer jumps down for it. <kbd>⌘</kbd><kbd>Z</kbd> (Ctrl+Z on Windows and Linux) still undoes it afterwards, and so does **History**.
- The **Tidy** tab is now called **Sort**, like the command.
- If a file stays, Sorta says which one and why, until you close the note.
- Files you unticked stay unticked after the others have moved.
- A folder that can't be opened says so in the middle of the page, in plain words.
- When a new file is sorted right after you moved files, the **Undo** for your own files stays.
- **Undo** only moves the file that Sorta moved. If you moved it away and another file has its name now, that one stays. Files you edited still go back.
- If you moved some of the files yourself, Undo puts back the rest. The others can still be undone once they are back where Sorta left them.
- The menu bar window and **History** say when you moved a file yourself, instead of offering an Undo that can't work.
- **Sort again** hands a file that you moved or put back to your rules once more. It is in the menu bar window and in **History**.
- The menu bar window is smaller. It keeps one switch for watching, and the switches for each folder are in **Settings**.
- Click a change in **History** to see its files: where each came from, where it went and what became of it. Each has its own **Undo**, which also takes the files that belong to it. A click on a file shows it in its folder.
- A change to one file has that file's name in **History**.
- `sorta undo` skips changes whose files are all gone, and undoes the last one that it can.
- **Duplicates** keeps the original. A file loses if its name or its folder's name says it is a copy, such as `beach copy.jpg`, `beach (1).jpg` or `dist copy/beach.jpg`. Of the rest, the oldest stays. Before, it was the one with the shortest name.
- When two rules fit a file, the top one now wins, and you can drag rules into order. From the keyboard, use <kbd>⌥</kbd><kbd>↑</kbd> and <kbd>⌥</kbd><kbd>↓</kbd> on the dots of a rule, or Alt on Windows and Linux. Your files are still sorted as before: Sorta turns the list around for you. A new rule goes to the top.
- A folder can have its own rules in the app. Choose it at the top of **Rules**, or click **Rules** in the folder. They start as a copy of the rules for all folders, and you can go back at any time.
- When you add or change a rule, Sorta says whether it is for all folders or for one.
- `sorta config list` shows the rule that wins first, and `sorta config add` puts a new rule at the top. A YAML file you wrote yourself still means what it did. Add `top_rule_wins: true` to it to have the top rule win.

## 0.9.1

- **Duplicates** can move the extra copies to the Trash, or set them aside as before. Both can be undone, and one copy always stays. `sorta duplicates --trash` does the same.
- When none of the files could be moved, such as to the Trash on a network drive, Sorta says why.
- <kbd>⌘</kbd><kbd>Q</kbd> closes the window, and Sorta stays in the menu bar and keeps watching. To really quit, click the icon and choose **Quit**. On Windows and Linux, Ctrl+Q does the same.
- On Windows, files in subfolders can go to the Recycle Bin too, also by a rule.
- Sorta leaves code projects alone. It never takes files out of one, also with subfolders on, when renaming and when looking for duplicates. Open a project itself, and Sorta says why it stays as it is, with **Tidy it anyway** if you mean it. The command has `--anyway`.
- The same goes for apps and photo libraries, Python environments, games, virtual machines, and the folder that a browser saves next to a web page. System folders are always refused.
- Files that belong together stay together. The video of a Live Photo goes where the photo goes, and so do a RAW photo with its JPEG, subtitles with their film, and the notes that photo apps keep next to a file. They get the same new name, and go back together. If one of them can't move, all of them stay. A web page that was saved with a folder stays next to it.
- With subfolders on, Sorta stays out of the Recycle Bin on external drives and the hidden Library folder on a Mac.
- Your own folders called "vendor invoices" or "target" are no longer skipped. A name in the list of what to leave alone only fits that exact name, and not every folder that starts with it.
- One file that can't be opened no longer stops the search for duplicates. Empty files don't count as duplicates.
- Files that are in iCloud and also on your Mac are no longer taken for files that are only in the cloud.
- Files in `images` stay there when a rule says `Images`.
- On a Mac, files on exFAT disks, such as most USB sticks and camera cards, can be moved. Before, every one of them was skipped.
- Long paths on network drives work on Windows, and a file with a name that Windows doesn't allow no longer stops everything else.
- **Watch for new files** is much quicker: a finished download is sorted after about a second, instead of 5 to 10. Files that programs write directly still wait until nothing has changed for five seconds.
- Sorta says when it can't watch a folder, for example because your Mac keeps it out, and helps you fix it. Before, the switch stayed on and nothing happened.
- A new file that can't be moved yet is tried again within seconds, and one bad file no longer stops the rest.
- Files that were in a watched folder before stay there when you edit them, or when you reconnect their disk.

## 0.9.0

- The first launch shows how Sorta works, and helps you pick a folder.
- Sorta can add a skill to Claude Code, Codex, Cursor, Gemini CLI and OpenCode, so you can ask them to tidy a folder. The first launch offers it, and it is in Settings.
- **Rename** does much more than change letter case, with every new name shown as you type:
  - Clean up names in one click: `(1)`, `copy` and `final_v3` go, and dates are written like 2026-12-22.
  - Build names from blocks, such as `{date} {place|name}`. Photos and videos know when and where they were taken, music knows its artist and title, and PDFs know their title. Places are looked up on your computer.
  - Find and replace text, also with regular expressions.
  - Type a name yourself for any file in the list.
- `sorta rename` has the same options, and `sorta guide` explains them to agents.
- Click Sorta in the menu bar or system tray to see the files that arrived today and where each one went, with an **Undo** for each. The switches for your folders are in the same window, which is made of glass on a Mac.
- On Windows, folders are shown by their name instead of their whole path.
- A rule can name the files it moves, also as they arrive in a watched folder.
- Rules can ask for more than a name: how old a file is, its size, the website it was downloaded from, and the text in a PDF. So a bank statement goes to Bank even when it is called `document(4).pdf`.
- A rule can move files to the Trash, such as installers older than 30 days. You can undo it. If your Mac keeps Sorta out of the Trash, put the file back from there yourself.
- A rule's folder can have the file's date in it: `Archive/{year}-{month}` makes a folder for each month.
- Keyboard shortcuts: open a folder, switch tabs, move the files, undo, add a rule and more. Settings lists them, and so do the menus on a Mac and on Windows.
- Sorta updates itself, and the `sorta` command with it. New versions download in the background, and Sorta switches to them the next time it starts, or when you choose **Restart to update**. You can turn this off in Settings. To get this version, run the install command once more.
- `sorta update` also updates the app that the command came with.

## 0.8.1

- **Add folder…** and **Choose a folder…** open the folder picker.
- On a Mac, the window's buttons line up with the rest of the toolbar.
- It is clearer which of **Tidy**, **Duplicates** and **Rename** is chosen, also with the pointer on another one.
- The built-in AI is gone, and with it the Groq key, `sorta agent` and AI names. Let your own agent use the `sorta` command instead: `sorta guide` tells it how.
- `sorta move` takes a list of moves and new names, with the same preview and undo as everything else.
- History leaves out old changes that can't be undone, instead of saying "0 files".
- Problems with the folder picker show on every page, not only in History.
- There is a new icon.
- If you saved a Groq key in 0.8.0, it is still in your system's password store as `io.github.electr1fy0.sorta.ai`. Sorta no longer reads it, so you can delete it there.
- `sorta update` says how to update the app when the command came with it.

## 0.8.0

Sorta is now a desktop app for macOS, Windows and Linux, and the `sorta` command comes with it. Both are new, and written in Rust.

**The app**

- See where every file will go, untick what should stay, and move the rest. Undo any change later.
- Watch folders and sort new files as they arrive. Sorta stays in the menu bar or system tray, where you can turn watching on and off.
- Set aside duplicates, clean up file names, and edit your rules without opening a file.
- Ask in plain words, with your own Groq key.

**The command**

- `--json` prints one line and never asks anything, and `sorta guide` explains the tool to AI agents.
- `sorta apply` does exactly what a preview showed.
- `sorta recover` puts files back after a crash.

**If you used 0.7.0**

- Only files directly in the folder are touched. Add `--recursive` for subfolders.
- Scripts need `--yes`. Sending `y` to the command no longer works.
- Duplicates are set aside in `.sorta/duplicates` inside the folder.
- The default rules are new. Your own rules and history still work.
- `go install` no longer works. Use the install command in the README, `sorta update`, or `cargo install --git https://github.com/electr1fy0/sorta sorta-cli`.

**On a Mac**

The app isn't signed with an Apple certificate yet, so macOS blocks a copy downloaded in a browser the first time. Allow it under System Settings > Privacy & Security.
