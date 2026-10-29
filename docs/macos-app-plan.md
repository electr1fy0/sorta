# Sorta native macOS app implementation plan

Prepared: 26 October 2026. Status: implementation reference. Native application,
engine protocol, shared service, durable transactions, tests, and packaging are
implemented in this repository. See [development and verification](macos-development.md)
for current build instructions and distribution requirements. The phases below
retain the original design and intended completion criteria.

## 1. Product and technical decisions

Build a native SwiftUI app backed by a bundled Go executable. Keep the existing CLI and share the same organization engine between both clients.

| Decision | Proposed default | Reason |
| --- | --- | --- |
| UI | Swift + SwiftUI, with AppKit adapters as needed | Native windows, tables, menus, accessibility, and file interaction |
| Engine | Existing Go packages behind a new service layer | Reuse sorting, hashing, ignore rules, renaming, and transaction logic |
| Bridge | Versioned newline-delimited JSON over subprocess pipes | Simple packaging and streaming progress without a server |
| Process lifecycle | One helper per app session; one active job and one selected root at a time | Straightforward ownership, cancellation, and recovery |
| Deployment target | macOS 14 or later, subject to the initial build spike | A conservative baseline; use newer UI APIs conditionally |
| Architectures | Apple Silicon first; Intel is a separate release decision | Validate the primary environment before widening the test matrix |
| Distribution | Developer ID-signed, notarized download; App Sandbox disabled for the first release | Establish a direct distribution path for a file utility |
| Persistence | Versioned engine records and journals; small native preference files | Avoid adding a database before there is a demonstrated need |
| Initial release | Rule-based organization, deterministic renaming, reversible deduplication, rules, history, undo | Deliver a complete useful workflow before AI introduces additional planning complexity |
| Following release | AI renaming and natural-language goals | Add them through the same concrete plan/review/apply contract |

These defaults allow implementation to start without a product decision meeting. Confirm the macOS floor, Intel demand, and distribution preference before public beta.

SwiftUI supports embedding AppKit views and controllers when a native control requires it. [Apple: AppKit integration](https://developer.apple.com/documentation/swiftui/appkit-integration)

Deferred features: automatic folder watching, scheduled organization, menu-bar background processing, Finder extensions, cross-volume moves, permanent deletion, arbitrary historical undo, accounts, and cloud sync. These can be evaluated after the reviewed workflow is reliable.

## 2. What exists and what needs work

The repository already has useful package boundaries:

- `internal/sorter`: rule-based decisions.
- `internal/dupl` and `internal/hash`: duplicate discovery, content hashing, and cache.
- `internal/rename`: deterministic and model-assisted rename decisions.
- `internal/ignore`: ignore matching.
- `internal/agent`: directory summaries, model plans, and action execution.
- `internal/ops`: file operations, staging, rollback, history, and undo.
- `cmd`: Cobra commands, prompts, and much of the user-facing orchestration.

The desktop app must address these observed implementation details:

| Current behavior | Required change |
| --- | --- |
| `cmd/common.go` combines planning, prompts, selection, and apply | Extract reusable operations into a context-aware service; keep terminal interaction in the CLI |
| Core reporting writes formatted text to stdout | Replace it with typed events; the CLI renders those events and the helper encodes them |
| `ops.RecurseLevel` and `ops.DuplNuke` are package globals | Move them into explicit per-job options; desktop requests cannot inherit mutable state |
| `agent.ExecutePlan` runs actions sequentially, planning operations as it goes | Compile a complete concrete plan before any mutation |
| Agent `mkdir` calls happen outside the operation transaction | Represent directory creation in the plan and journal |
| Rollback actions are held in memory | Persist intent and progress so recovery survives a killed process |
| The final placement loop has no explicit context cancellation check | Define cancellation boundaries in every transaction stage |
| Empty folders and `.DS_Store` can be removed after the transaction is recorded | Disable this implicit cleanup for desktop jobs; future cleanup must be explicitly planned |
| History is primarily a list of completed transactions | Add transaction states and separate committed results from cleanup warnings |
| Undo swaps recorded paths | Add file identity and destination-conflict checks before restoring anything |
| Duplicate results primarily describe moves and do not expose complete groups | Return duplicate groups, keeper candidates, and a selected keeper |
| Config loading can create defaults; duplicate scans save cache data | Make preview free of changes to user content; explicitly allow app-owned cache writes |
| CLI, config, cache, and history default to `~/.sorta` | Inject storage locations and define a compatible legacy import path |

The existing tests are a foundation, but their current status must be measured during implementation. This planning work has not run them or verified the README's coverage claims.

## 3. User experience

The main loop is:

**Choose folder → choose action → analyze → review exact changes → apply → inspect result or undo.**

### Main window

- Sidebar: saved folders, Rules, and History.
- Toolbar: choose folder, action selector, Analyze, and contextual progress/cancel controls.
- Main area: a review table with selection, action, current relative path, proposed relative path, size, and status.
- Optional inspector: file details, why a rule matched, duplicate comparison, or conflict explanation.
- Review footer: selected operation count, selected bytes, warnings, and Apply Selected.

Use native spacing, system typography, semantic colors, and familiar selection behavior. Begin with `NavigationSplitView` and `Table`. Introduce an AppKit table only if measured performance or interaction needs justify it.

### Required screens and states

1. **Welcome / empty folder:** choose a folder or drop one onto the window; no account setup.
2. **Folder workspace:** action options and the effective rule source are visible.
3. **Analysis:** stage, file/byte counts, and Cancel. Discovery can be indeterminate; do not invent a percentage.
4. **Review:** filter changes, select/deselect rows, inspect conflicts, and apply the selection. A blocked selection cannot be applied.
5. **Duplicate review:** group identical files, choose which copy to keep, and move selected extras to reversible holding storage.
6. **Rename review:** preview deterministic case transforms using the same operation table.
7. **Rules editor:** add/edit/reorder rules, test sample names, and edit ignore patterns.
8. **History:** outcomes, affected folder, time, operation counts, details, and availability of undo.
9. **Recovery:** explain an interrupted transaction, offer safe recovery, and show exact files needing attention if automatic recovery is blocked.
10. **Settings:** folder preferences and storage information; provider and credential controls arrive with AI.

Keyboard and accessibility work is part of each screen: full keyboard navigation, meaningful VoiceOver labels, visible focus, text alongside status icons, sufficient contrast, and correct light/dark appearance. Use Command-O for folder selection and standard Settings behavior. Route Command-Z to the most recent eligible file transaction only in the workspace context, preserving text-editing undo elsewhere.

## 4. Architecture and repository layout

```text
SwiftUI views
    ↓
@MainActor workspace state and feature models
    ↓
EngineClient actor — request routing, decoding, lifecycle
    ↓ Foundation Process + pipes
sorta-engine — protocol adapter
    ↓
organization service — plan, validate, apply, history, recovery
    ↓
existing Go domain packages and filesystem adapters

CLI commands → the same organization service
```

The Swift app owns presentation, folder selection, preferences, and Keychain access. Go owns scan policy, rule interpretation, file decisions, authoritative plans, transactions, and history. Do not implement a second set of rules in Swift.

Proposed additions:

```text
engine/main.go                   # separate Go entry point; root CLI main stays intact
internal/service/                # application use cases and injected dependencies
internal/protocol/               # wire DTOs, framing, dispatch, protocol tests
internal/plans/                  # concrete plans, selection validation, fingerprints
internal/transactions/           # durable journal, root locking, recovery
macos/Sorta.xcodeproj/
macos/Sorta/App/
macos/Sorta/Features/Workspace/
macos/Sorta/Features/Duplicates/
macos/Sorta/Features/Rename/
macos/Sorta/Features/Rules/
macos/Sorta/Features/History/
macos/Sorta/Features/Settings/
macos/Sorta/Engine/
macos/Sorta/Platform/
macos/SortaTests/
macos/SortaUITests/
protocol/v1/                     # contract documentation and cross-language fixtures
scripts/                         # build, package, and verification scripts
```

Use a separate top-level `engine/` entry point because the existing root `cmd/` directory is the CLI package, not the conventional collection of independent Go executables. Update GoReleaser with explicit CLI entry points so adding the helper cannot change the published CLI artifact.

Keep wire types separate from Go structs. Stable string operation kinds and error codes prevent internal refactors or enum ordering from changing the protocol.

## 5. Shared Go service

Introduce APIs conceptually equivalent to:

```go
Plan(ctx, PlanRequest, EventSink) (PlanResult, error)
GetOperations(ctx, PlanID, Cursor, Limit) (OperationPage, error)
ValidateSelection(ctx, PlanID, Selection) (SelectionResult, error)
Apply(ctx, PlanID, Selection, EventSink) (TransactionResult, error)
ListHistory(ctx, HistoryQuery) (HistoryPage, error)
PlanUndo(ctx, TransactionID) (UndoPlan, error)
ApplyUndo(ctx, UndoPlanID, EventSink) (TransactionResult, error)
InspectRecovery(ctx, Root) (RecoveryStatus, error)
Recover(ctx, RecoveryRequest, EventSink) (RecoveryResult, error)
```

Inject filesystem access, data/cache locations, configuration source, clock/ID generation, event reporting, and model client. Replace package globals with job options. Keep pure classification and formatting separate.

Refactor one feature at a time and route the corresponding CLI command through the service. Preserve documented CLI flags and config precedence. New journal/locking requirements apply to the updated CLI too, so the two supported clients follow the same rules. Older CLI binaries cannot be made to honor new locks; document that simultaneous use with an older version is unsupported.

## 6. Engine protocol

Launch the bundled helper directly by URL; do not invoke a shell or search the user's PATH. Resolve it from `Sorta.app/Contents/Helpers/sorta-engine`. Foundation provides subprocess management and pipe-based standard streams. [Apple: Process](https://developer.apple.com/documentation/foundation/process)

### Contract

- UTF-8 NDJSON: one JSON envelope per line; a reader must handle partial reads and several lines in one read.
- Stdout contains protocol messages only. Stderr contains bounded, redacted diagnostics.
- Every request has `protocol_version`, `request_id`, `method`, and `params`.
- Responses identify the request, job, and event kind; job events include a monotonic sequence number.
- A handshake advertises protocol version, app/engine build compatibility, and capabilities.
- Exactly one terminal response per request/job: succeeded, failed, or cancelled.
- Errors carry a stable code, readable message, optional operation ID, and a recovery action.
- Bound frame sizes and operation-page sizes. Stream/paginate records instead of sending a giant directory listing.
- Serialize writes through one encoder to prevent concurrent events interleaving.
- Throttle/coalesce high-frequency progress, never terminal results or operation failures.
- Keep the request reader active during work so `cancel` can reach the job.
- Reject a second work job as busy in v1; allow cancel/status while the job is active.
- Reject incompatible versions; use capabilities for supported optional fields and events.

Illustrative exchange:

```json
{"protocol_version":1,"request_id":"r1","method":"plan","params":{"root":"/Users/example/Downloads","mode":"rules"}}
{"protocol_version":1,"request_id":"r1","job_id":"j1","seq":1,"event":"progress","stage":"discovery","files_seen":240}
{"protocol_version":1,"request_id":"r1","job_id":"j1","seq":2,"event":"completed","result":{"plan_id":"p1","operation_count":42}}
{"protocol_version":1,"request_id":"r2","method":"apply","params":{"plan_id":"p1","selection":{"include":["op1","op2"]}}}
```

The helper owns the authoritative plan. The app submits a plan ID and operation IDs, never arbitrary replacement source/destination paths. Selection changes are checked against dependencies and destination conflicts. For very large selections, support an all-with-exclusions representation.

On helper exit, invalidate unfinished request handles and in-memory plans. A preview can be regenerated after restart; an interrupted transaction must be recovered from its journal. Never replay an apply request automatically after an uncertain result. Give apply requests an idempotency key so a retry can retrieve the existing transaction outcome.

## 7. Concrete plans and file safety

### Plan contents

Each plan records a random ID, root identity, scan options, effective config snapshot/digest, creation time, source fingerprints, operations, dependencies, warnings, and aggregate counts. Each operation has a stable ID, action kind, original file identity, source/destination relative paths, size, and human-readable reason. Internal staging paths are engine-generated.

Planning must not rename, delete, create folders in, or otherwise reorganize the selected tree. App-owned cache updates are allowed and kept separate. Do not create a project config merely to produce a preview; use in-memory defaults until the user saves rules.

### Revalidation and execution policy

1. Acquire a shared engine/CLI mutation lock before apply, undo, or recovery. Use a conservative per-user global mutation lock in v1 to cover nested roots; narrow it later only if needed.
2. Verify root identity, operation IDs, dependencies, source fingerprints, and all destination constraints.
3. Enforce root containment using filesystem-aware resolution; string prefix checks are insufficient. Recheck parent identities as operations execute and use handle-relative/no-follow filesystem operations where supported to reduce symlink-swap races.
4. Require one volume in v1, including staging paths and destinations; reject nested mount-point crossings.
5. Prevent overwrites using an atomic exclusive placement primitive on macOS. A prior existence check alone has a race. The Go `os.Rename` contract permits replacing an existing destination. [Go: os.Rename](https://pkg.go.dev/os#Rename)
6. Handle case-only renames, Unicode filename behavior, cycles, and destination aliases explicitly. Test on both case-sensitive and case-insensitive volumes.
7. Skip symlinks and Finder aliases as an explicit policy; Finder aliases need separate detection from POSIX symlinks. Treat `.app`, photo libraries, and other packages as opaque; reject unsupported package internals.
8. For supported local files, same-volume renames should retain metadata; verify permissions, extended attributes, resource forks, and tags in integration tests. Preserve hard-link identity and explain that deduplicating another link may save no physical space.
9. Avoid automatically materializing cloud-only files. Initially mark File Provider/iCloud placeholders unsupported or require explicit download, with a clear diagnostic.
10. Treat changed files as stale plans. Return affected operation IDs and require review of a new plan rather than silently changing behavior.

Metadata fingerprints detect common changes; they do not prove unchanged content. Revalidate full hashes for duplicate keeper/candidate files, bypassing stale cache assumptions, and recheck immediately before moving them. Handle files changing during reads as errors. This is a best-effort local filesystem contract, not isolation from unrelated programs writing open files.

For the first release, reject unsupported network/removable filesystems rather than claim the same crash durability everywhere. Extend the supported-volume matrix after actual testing.

### Durable transactions

Build on the existing staging design but add a versioned journal in the selected root's `.sorta/transactions/<id>/` directory on the same volume.

- Record and flush each intended mutation before performing it, then record completion.
- Persist source/destination identities and enough information to reconcile a crash between mutation and completion recording.
- Track states such as prepared, staging, placing, committed, rolling_back, recovered, and needs_attention.
- Journal created directories; recovery may remove only engine-created directories that are still empty.
- A file placed and committed is success even if later cache/temporary-file cleanup fails; surface cleanup as a warning and retry it safely.
- Never delete the only recoverable copy of a user file during cleanup.
- Retain committed operation metadata for undo; purge transient journals only after the authoritative outcome is durable.
- On startup, discover interrupted transactions for known roots; require reconnecting an unavailable volume before recovery.
- Recovery and rollback must also use no-overwrite checks. Stop with specific paths if someone has occupied an original location.

Do not describe a multi-file transaction as globally atomic to other apps. The guarantee is a reviewed set of operations with rollback/recovery under the tested filesystem and interruption scenarios. Power-loss guarantees require separate flush and filesystem validation; a process-kill test alone does not establish them.

### Cancellation, quit, and undo

- Cancel discovery/model calls promptly through context cancellation.
- During apply, cancel at a safe boundary, complete rollback, and emit the final rollback outcome.
- On quit, request cancellation and keep the app alive until a safe stop or commit. If the helper is forcibly killed or the UI disappears, leave the journal recoverable.
- Default to the latest eligible transaction for that root. Arbitrary out-of-order undo is deferred.
- Preview undo, verify identities and original destinations, and execute it through the same durable transaction path.
- A changed or occupied restore location is a conflict, not permission to overwrite.
- Record the undo relationship durably and idempotently, including if the app closes after restoration but before receiving the response.

## 8. Native client and storage

### Swift responsibilities

- `EngineClient` actor owns `Process`, pipe readers, a serialized write queue, request continuations, `AsyncStream` job events, and lifecycle handling.
- Workspace models are `@MainActor`; filesystem and pipe work stays away from the main actor.
- Make the visible state explicit: idle, analyzing, reviewing, validating, applying, rollingBack, completed, failed, and recoveryRequired.
- Discard events for obsolete workspace generations/request IDs so a previous scan cannot replace a newer review.
- Show recoverable errors inline with actions: choose folder again, regenerate plan, reconnect volume, or inspect recovery.
- Use an AppKit bridge for `NSOpenPanel`, Finder reveal, and Quick Look where useful. Avoid loading thumbnails for every row at once.
- Preserve selection by operation ID while sorting/filtering; use bounded page caches for large reviews.

### Storage ownership

| Data | Proposed location / owner |
| --- | --- |
| Window and simple UI preferences | UserDefaults, Swift |
| Saved folder bookmarks | Application Support/Sorta, Swift folder-access service |
| Desktop engine history and migration metadata | Application Support/Sorta, Go service |
| Hash cache | Caches/Sorta, Go service |
| Transaction staging and recovery journal | Selected root/.sorta/transactions, Go service |
| Existing CLI global rules | `~/.sorta/config`, read through the shared config resolver |
| Project rules | Selected root/.sorta/config |
| Provider credentials | macOS Keychain, Swift |

Pass engine paths explicitly at launch. The CLI keeps its existing storage defaults. Retain config precedence: explicitly chosen config, project config, global config, then in-memory defaults. Show the effective source in the UI.

Treat old CLI history as legacy records; do not silently rewrite it. Initially show imported legacy transactions as read-only unless their safety metadata can be validated. New transactions from either updated client retain a durable root-local reference so both can discover them. Locks cover operations regardless of which history directory a client uses.

Keep optional historical records separate from the correctness-critical journal: a missing history index can be rebuilt from known root records. Never delete a pending recovery journal as ordinary cache cleanup.

### Permissions and signed app behavior

Use user-initiated folder selection and test read/write access through the bundled helper. Developer ID distribution without App Sandbox still has macOS privacy restrictions. Validate Documents, Desktop, Downloads, external-volume denial, app relaunch, and relevant usage descriptions in the signed application; a helper launched from Terminal is not a sufficient permissions test.

Persist regular bookmarks for saved locations, handle stale bookmarks and renamed folders, and offer reselection on lost access. If App Sandbox is introduced later, use security-scoped bookmarks, balance access lifetimes, and validate actual helper access/inheritance rather than assuming a path grants authority. [Apple: accessing files from App Sandbox](https://developer.apple.com/documentation/security/accessing-files-from-the-macos-app-sandbox), [Apple: security-scoped bookmarks](https://developer.apple.com/documentation/foundation/nsurl/bookmarkcreationoptions/withsecurityscope)

## 9. Feature delivery details

### Rule-based organization

Reuse the Go matcher. Return the matched rule and reason for each move. Respect existing ignore behavior and recursion options. The first slice can load existing rules; the full editor comes later.

### Reversible duplicate management

Return groups with stable IDs, member metadata, verified content identity, and a default keeper. Let the user change the keeper, then generate a revised concrete plan before apply. Place extras in an engine-managed holding directory excluded from scans, with deterministic collision-safe names and reversible recorded paths. Inspect how the current CLI excludes its `duplicates/` directory before sharing the new policy.

Do not expose `--nuke` in the desktop release. Report bytes moved into holding separately from disk space freed: moving a duplicate on the same volume does not free storage. A later Trash/permanent-delete feature needs its own lifecycle and undo semantics.

### Deterministic renaming

Support existing case transformations, preserve extensions according to the engine's rules, show before/after paths, and identify collisions before execution. Swaps and case-only changes use staging. If a chosen subset breaks a dependency, show the required group rather than silently selecting additional operations.

### Rules editor

Provide keyword/extension matches, regex, all/any semantics, priorities, fallback rules, and ignore patterns. Compile and validate using Go. Return a typed editor representation without compiled regex objects. Save atomically with an on-disk revision check so external CLI edits are not overwritten. Detect unsupported config fields/formatting and preserve the original or require explicit conversion; do not silently discard them.

### History and undo

List paginated records and distinguish committed, undone, failed with full rollback, committed with cleanup warning, and needs attention. Link to the folder in Finder. Enable undo only for transactions meeting identity, dependency, and retention requirements. Define multi-level latest-first undo explicitly; the current history reader does not supply a general undo stack.

## 10. AI phase after the deterministic release

AI features use the existing model adapter but require these changes:

1. Inject credentials, model, and base URL explicitly; keep environment-variable behavior as a CLI adapter. Store desktop secrets in Keychain and pass them transiently over the private process pipe; exclude them from journal, request logs, history, and crash diagnostics. [Apple: Keychain services](https://developer.apple.com/documentation/security/keychain-services)
2. Show what leaves the machine before enabling AI: current goal planning sends directory names, sampled relative filenames, counts, and the instruction. Audit rename prompts separately. Do not claim document-content understanding when the implementation has only filenames.
3. Honor the same ignore policy when building model snapshots, bound prompt size, expose sampling limits, and allow cancellation, timeout, and retry.
4. Return clarification requests as protocol events with a continuation token and a native input form; resume from preserved session context.
5. Convert abstract agent actions into a complete concrete operation graph against a virtual directory state. A rename after a sort must see projected paths while file content reads resolve to original files.
6. Resolve every model-generated filename during planning. Applying an approved plan performs no new model calls and never reinterprets the original instruction.
7. Include mkdir and all dependent changes in the same transaction. For an initial narrower AI beta, reject action compositions the compiler cannot safely preview rather than applying stages invisibly.
8. Selection changes must preserve dependency groups or produce a revised reviewed plan. Repeated model output cannot bypass containment or collision validation.
9. Reuse the existing review table for exact changes; show the model's summary as context, not as the entire approval surface.
10. Test with a fake model client and fixed responses. Live-provider smoke tests are optional developer checks, not required CI credentials or paid calls.

Completion criterion: a natural-language request produces an exact reviewable plan; clarification, rejection, apply, cancellation, recovery, and undo follow the same engine rules as deterministic features.

## 11. Build and distribution

Run a packaging spike in the first phase so permission/signing problems surface early.

1. Verify a full Xcode installation and choose/pin the supported build version. The currently selected developer directory is `/Library/Developer/CommandLineTools`; Swift is available, but this does not establish a complete Xcode app build environment.
2. Build `sorta-engine` from the same revision as the app using an explicit Go version and target architecture. Embed app/engine revision and protocol version.
3. Copy the helper into the app bundle before signing. Sign nested executable code first, then the app, with appropriate hardened-runtime settings. Do not rely on a CLI self-update operation to replace bundled code.
4. Add macOS CI for Go filesystem integration, protocol fixtures, app build, Swift tests, and selected UI tests. Preserve the existing Linux CLI checks and release path.
5. Make CLI and desktop tag/release triggers unambiguous so a desktop tag cannot accidentally publish an unrelated CLI release.
6. Release builds use Developer ID signing, notarization, and stapling. Signing credentials live in CI secrets and a temporary keychain, not the repository.
7. Verify signatures, notarization, first launch under Gatekeeper, helper launch, file permissions, and one full operation/undo flow from the distributed artifact.
8. Test on a clean Mac/user account without Go, Homebrew, or an installed `sorta` command.
9. Start with a downloadable DMG and manual update flow. Each app release contains its matching engine. Automated updates can follow after the release pipeline is dependable.

Apple describes Developer ID signing and notarization for direct distribution. [Apple: Developer ID](https://developer.apple.com/developer-id/), [Apple: resolving notarization issues](https://developer.apple.com/documentation/security/resolving-common-notarization-issues)

## 12. Implementation sequence and completion gates

Effort is an initial estimate for one experienced developer working primarily on this project. Allow roughly **7–10 weeks for the deterministic release** and **2–4 additional weeks for AI**. Re-estimate after the filesystem recovery prototype; its findings may change the schedule materially.

| Phase | Work | Completion gate |
| --- | --- | --- |
| 0 — foundations and packaging spike | Capture CLI baseline; verify Xcode; create native app and helper; choose minimum OS; test a signed helper scanning a user-selected test folder | A bundled app launches the correct engine without PATH dependencies; permissions behavior is demonstrated |
| 1 — shared service | Extract rule planning and apply; inject options/storage/events; adapt CLI; define v1 wire types and fixtures | CLI behavior remains compatible; service can plan without terminal prompts or content mutation |
| 2 — protocol and Swift client | Handshake, request routing, framed reads, pagination, progress, cancellation, process exit handling | Swift and Go pass shared fixtures; fake and real helpers exercise success, failure, and restart |
| 3 — plan validation and recovery | Plan IDs, selection dependencies, source identity, exclusive placement, mutation lock, durable journal, recovery and safe undo | Interrupted/failed operations recover without overwriting unrelated files; uncertain outcomes are discoverable |
| 4 — first complete native slice | Folder picker, rule scan, review table, selection, apply, result, undo | A user can organize a disposable fixture folder and restore it without Terminal |
| 5 — duplicate and rename workflows | Duplicate group API/keeper selection, holding area, case transforms, collision/dependency UI | Both features use concrete reviewed plans and the same recovery/undo path |
| 6 — rules, history, and settings | Native rule editor, config revision checks, paginated history, saved folders, storage/migration behavior | Existing project configs work; editor does not lose data; restart preserves settings/history |
| 7 — scale and native quality | Large-folder profiling, bounded event flow, accessibility, keyboard behavior, signed-app permissions testing | Representative large fixtures remain responsive and resource usage is recorded |
| 8 — public beta and release | macOS CI, artifact checks, signing/notarization, clean-machine install, beta fixes and documentation | A clean downloaded build completes scan/review/apply/undo and interruption recovery |
| 9 — AI | Keychain/provider setup, prompt audit, clarification, virtual planning, concrete operation graph | AI plans apply exactly as reviewed without model calls during execution |

The dependency chain is service → protocol/client → safe plan/apply → native vertical slice → feature completion → release. Packaging/permissions validation starts in phase 0 and repeats on release artifacts. Do not expand into background automation before this chain is complete.

## 13. Verification plan

### Go and filesystem behavior

- Preserve existing tests and add focused tests for new service and transaction contracts.
- Cover stale plans, invalid selections, duplicate destinations, rename cycles, case-only changes, Unicode names, symlink substitution, permission denial, and same-volume enforcement.
- Inject failure before/after journal writes, staging moves, final placement, commit, history indexing, undo, and cleanup.
- Kill the helper after each mutation boundary; restart and prove recovery reconciles actual file identity with journal state.
- Test app/CLI lock contention, nested roots, stale locks, and unavailable volumes.
- Run macOS integration tests on real disposable APFS fixtures, including a case-sensitive test volume; an in-memory filesystem cannot establish macOS rename or permission behavior.
- Compare names, content hashes, metadata, and unrelated files before/after rollback and undo.
- Validate duplicate mutation detection, hard links, ignored holding directories, and keeper changes.

### Protocol and Swift

- Shared Go/Swift fixtures for every request, response, enum, error, and optional field.
- Partial JSON reads, multiple frames, oversized/malformed messages, unknown capabilities, version mismatch, pipe backpressure, and helper exit.
- Model-state tests for stale events, cancellation while applying, rollback failures, and duplicate apply retries.
- Use a fake `EngineClient` for view-state testing and a real helper for bridge integration.
- Keep UI tests focused on user-critical paths: choose fixture folder, review/select/apply, restart/history, undo, denial, and recovery.

### Performance and release gates

- Measure 10,000- and 100,000-file metadata fixtures, plus duplicate-heavy and large-file fixtures.
- Record scan duration, bytes hashed, cache hit rate, peak memory, event volume, time to display the first review page, and cancellation latency on a named reference machine.
- Initial UX target: usable first review page within one second after the plan is ready, and local analysis cancellation acknowledged within one second under normal disk conditions. Apply/rollback time depends on safe completion; report its real state.
- UI stays interactive during scanning/hashing; large reviews do not require a view per operation or unbounded message buffering.
- Require existing Go checks, new macOS integration checks, Swift tests, and release-artifact verification before beta promotion.
- Treat power-loss, removable-volume, network-share, File Provider, and background automation support as explicit additional validation work, not implied by passing process-kill tests.

## 14. First implementation batch

Start with a small batch that establishes the interface and proves the architecture:

1. Create the native project and an embedded helper that supports `hello` and read-only scan.
2. Add Go `service` types and typed event reporting for rule-based planning.
3. Add protocol envelopes and shared Swift/Go fixtures.
4. Build `EngineClient` plus a folder picker and read-only operation preview.
5. Demonstrate signed app/helper folder access with a disposable test tree.
6. Write down measured findings, adjust the recovery design, then implement apply and undo behind the same reviewed-plan boundary.

The first reviewable milestone is a native app that opens a folder and shows real proposed Sorta operations. The first usable milestone adds transactional apply and safe undo. Neither requires implementing AI, a rules editor, or background services first.
