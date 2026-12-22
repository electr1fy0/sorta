# How the new Sorta will work

**The Mac app and the terminal will offer two ways to review the same kind of file plan.** Both will use the same Rust code to decide what should move, check that it is still safe to move it, and record enough information to undo it.

This is the proposed replacement for today's Swift app and Go tools. The first release keeps the Mac app and the Mac, Linux and Windows CLI. The rewrite will happen alongside the current product. You can judge progress from the [six demos](#six-demos-to-judge-progress) below.

## The whole system in one picture

Read down from whichever way you use Sorta. Each arrow shows who calls whom. Results, warnings and progress travel back up.

```mermaid
flowchart TD
    A["Mac app · Rune"] -->|"Private messages over pipes"| E["Bundled Rust helper"]
    H["Person at a terminal"] --> C["Rust CLI"]
    B["Script or AI assistant"] -->|"sorta machine"| C
    E --> S["Shared Rust service code"]
    C --> S
    S --> F["Inspect folders, rules and file contents"]
    S --> P["Build a proposed list of changes"]
    S <-->|"Optional AI tasks only"| L["Provider adapter"]
    L <-->|"Limited task context and suggestions"| X["External model"]
    S -->|"Check the approved changes again"| T["Transaction manager"]
    T -->|"Stage, move, record and restore"| D["Selected folder and its .sorta records"]
```

**What actually runs?** Opening the Mac app starts a window and a helper process. Running a terminal command starts the CLI. The helper and CLI each contain a copy of the shared service code. They can run independently. There is no central server to install or keep running.

**Why keep the helper?** The window can stay responsive during long scans and report a helper crash. Keeping the current message format also lets us test the old app with the new helper and vice versa. The tradeoff is that the app must handle missing replies. If the helper disappears during a move, the app reconnects and checks the transaction record before offering another action.

**What does Rune do?** Rune draws the window, lists and editors and handles input. The app remembers which folder you selected, which rows you checked and whether you have unsaved edits. Every preview belongs to a specific folder and request. If you switch from Downloads to Photos while a scan runs, the late Downloads result cannot replace the Photos view.

## Follow one PDF from preview to undo

Imagine Downloads contains `invoice.pdf` and `notes.txt`. Your rule sends PDFs to Documents. There is no Documents folder yet.

| Step | What you see | What Sorta does |
|---|---|---|
| 1. Choose Downloads | Organize opens with your rules | Checks which folder you opened, loads its rules and skips ignored files. A folder's rules replace the global rules. Built-in defaults cover a fresh installation. |
| 2. Preview | Two rows appear, “Create Documents” and “Move invoice.pdf → Documents/invoice.pdf” | Records which file it saw and how the two actions depend on each other. The PDF stays put. |
| 3. Review | Selecting the move also selects the folder it needs | Checks that your choices form a complete plan. Clearing the folder also clears the dependent move. The unrelated text file stays untouched. |
| 4. Apply | You see progress or a message asking for a fresh preview | Takes a lock so another cooperating Sorta process cannot write at the same time. Checks the file and destination again. A different PDF with the same name invalidates the preview. |
| 5. Finish | History shows the completed change | Records the intended move, moves the PDF into temporary storage on the same drive, creates Documents, places the PDF and records completion. |
| 6. Undo from the CLI | You can review the reverse move even after closing the app | Reads the folder's history, verifies the moved PDF and original location, and records the reversal as a new transaction. |

The most useful test is to put a **different** `invoice.pdf` in Downloads before step 6. Undo must leave both files intact and explain the conflict. A history entry tells Sorta what happened. It never gives Sorta permission to overwrite a newer file.

### What if Sorta crashes halfway through?

A **transaction** groups the approved changes into one recorded job. Its **journal** is a checklist on disk that survives the process. Staging gives files a temporary home while paths change, which also makes swapping two names possible.

- **Before completion**, recovery checks the journal and the actual files, then tries to return them to their original locations. If a location is occupied or a staged file changed, Sorta stops and shows what needs attention.
- **After completion**, a missing success message does not justify moving the files a second time. Sorta looks up the recorded result. Reversing completed work is an explicit undo.
- **While another app is editing files**, the Sorta lock cannot stop that app. Sorta must check for changes during the move and avoid overwriting anything. Other apps may see intermediate steps. Recovery tests simulate process crashes and do not guarantee survival of every drive failure.

## How other features fit

| Feature | What changes in the workflow |
|---|---|
| Rename | The planner proposes new names and groups changes that must happen together, such as swapping two names. Review, apply and undo stay the same. |
| Duplicates | Sorta compares sizes, then a small sample, then full file hashes. You choose the copy to keep. Changing the keeper requires a new plan. Other copies move into holding so you can undo. **Holding does not free disk space.** |
| Permanent removal | The existing CLI-only `duplicates --nuke` is an irreversible exception. It needs separate safeguards and tests. The desktop app offers no permanent deletion. |
| Rules editor | Editing changes a draft. Saving checks whether someone else edited the file since you opened it. Advanced rules stay editable as raw text. Saving rules and moving files are separate actions. |
| Auto-Sort | Turning it on for a folder authorizes future rule-based moves while the app runs. New top-level files must look unchanged across checks five seconds apart. This delay cannot prove a download is finished. Automatic moves go into the same undoable history. |
| AI goals and AI rename | An explicit provider command can send task context, including filenames and your instructions, to the configured model. Its suggestions go through local planning and validation. The model has no direct file access. Ordinary sorting, case changes and duplicate detection work locally. |
| Scripts and assistants | A one-off command returns a preview and a token identifying it. A later apply rebuilds the plan and checks the token. The person or calling tool still decides whether to approve. A longer session can keep a plan open, review pages, select a subset and cancel work. |

## What survives when you quit

| Location | What lives there | Why it matters |
|---|---|---|
| Inside the chosen folder, `.sorta/config` | Rules for this folder | A project can organize files differently from your other folders. |
| Inside the chosen folder, `.sorta/transactions/` | Job records and temporary staging | The CLI and app can inspect and undo each other's work. |
| Inside the chosen folder, `.sorta/holding/` | Actual duplicate files moved aside | Deleting this folder can destroy the copies needed for undo. |
| Your home folder, normally `~/.sorta/` | Global rules and older CLI history | The CLI can use `SORTA_DIR` to change this location. Older global history remains separate from folder history. |
| Mac preferences and app storage | Saved folder references, watcher choices and app settings | The new app should recognize existing folders and ask for access again if a reference is stale. |
| Cache | Results of previous file hashing | Sorta can rebuild these. A cached match alone cannot authorize a move. |

A live preview belongs to the process that created it. Closing that session discards the preview. A completed transaction stays in the folder. **Keep the folder's hidden `.sorta` directory with its files**, especially if a job was interrupted.

## Six demos to judge progress

Each demo pairs a working feature with something deliberately going wrong. Use disposable sample folders. These are acceptance criteria for the future build.

| Milestone | What you should be able to see | What should happen when something goes wrong |
|---|---|---|
| 1. Prove the design | Scroll a large sample list in Rune, select by keyboard and edit a rule on a real Mac. | Resize the window and switch focus mid-edit. The draft and selection survive. A screen reader can identify the controls. |
| 2. Agree on a preview | Open the same sample folder in the app and CLI. Both propose the same changes in the same order. | Switch folders during a scan. The old result stays out of the new view. No managed file has moved. |
| 3. Trust the moves | Apply in the app and undo from the terminal. | Stop the helper halfway through. Recovery accounts for every file and preserves any newer occupant. |
| 4. Match everyday workflows | Try rules, rename, duplicate keepers, Auto-Sort, AI with a simulated provider and scripted reviews. | Change a keeper or edit a rule externally. An outdated review or save cannot silently win. |
| 5. Rehearse the upgrade | Start with old preferences and history, install the candidate, then return to the previous compatible build. | An unfamiliar journal blocks changes and points to recovery. No history or held file gets discarded. |
| 6. Release and retire the old code | Install the signed app and CLI on clean machines, then repeat the PDF example. | A failed safety check stops release. Keep a working rollback build through the first release cycle. |

## Where to go deeper

A Rust **crate** is a unit of code built by Cargo, Rust's build tool. Most of Sorta's crates are libraries included in the three programs. You won't need to install them separately.

- **Window and communication** — `sorta-desktop`, `sorta-wire`, `sorta-engine` and `sorta-cli` handle interaction and messages.
- **Decisions** — `sorta-model` defines the vocabulary, `sorta-plan` proposes changes, `sorta-provider` handles optional AI requests and `sorta-service` coordinates the workflow.
- **Disk access** — `sorta-fs` handles platform-specific file operations. `sorta-store` controls when managed files may change and records the outcome.
- **Development** — `sorta-testkit` provides repeatable examples and simulated failures. `xtask` runs project checks and packaging.

See the [technical architecture](README.md) for precise boundaries, the [work queue](tasks.md) for implementation order and the [verification plan](verification.md) for the automated evidence behind each demo.
