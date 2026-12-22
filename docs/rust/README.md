# Sorta in Rust and Rune

For a plain-language overview, [follow one PDF through the app and CLI](guide.md).

Proposed implementation plan against `c33bf65bc5a70911e150664d8903189fb256498a`. Start with [the work queue](tasks.md) and [verification contract](verification.md). The [test inventory](legacy-tests.csv) is the initial traceability checklist. Nothing in this directory changes the shipping build.

## Destination

Rewrite all first-party application, CLI, engine, test harness and build orchestration code in Rust. Keep the existing file formats, automation interface and user workflows. Use Cargo, platform SDKs and signing tools, declarative CI and bundle metadata. No runtime Go, Swift, Python, webview or JS. Build alongside the current product until the replacement passes comparison and recovery drills. Use the existing source as a specification and test oracle. Avoid line-for-line ports of obsolete paths.

Preserve macOS 14+ for the app and Darwin, Linux and Windows for the CLI. Capture the actual architecture list from release artifacts before choosing Rust targets. Additional desktop ports are separate work. The proposed process boundary keeps the app's bundled helper for crash isolation, the existing v1 interface and compatibility testing. All three binaries come from one workspace, version and lockfile.

| Cargo package in crates/ | Owns | Dependency rule |
|---|---|---|
| sorta-model | Typed relative paths, identities, immutable operations, groups, warnings, selections, errors and transaction states | Pure values and invariants, no UI or IO |
| sorta-plan | Configuration, ignore, classification, case transforms, duplicate grouping, dependency compilation | Model and injected snapshots only |
| sorta-fs | Traversal, opened roots, capabilities, identity, hashing and cache, platform adapters | Model. Keep unsafe platform calls small, documented and audited |
| sorta-store | Lock, journal, exclusive stage/place, undo, recovery, legacy reads, revision-checked config writes | Model and fs. Sole authority for managed file mutations |
| sorta-provider | Prompt, bounded tool session, structured proposals and clarification | Model and injected transport. No write handles |
| sorta-service | Orchestration, progress, cancellation, plan sessions, validation, auto-sort, history | Combines above. One authoritative apply path |
| sorta-wire | Explicit v1 DTOs, frame codec, error mapping, client and server dispatch interfaces | Model only. Separate wire defaults from domain defaults |
| sorta-engine | Binary, stdio lifecycle, dispatch to service | Wire and service. Reuse server entry point for machine serve |
| sorta-cli | Binary named sorta, command parsing, terminal review, JSON one-shots, update | Service and server entry point. No Rune dependency |
| sorta-desktop | Sorta executable, Rune views, reducer, engine client, macOS integration | Wire and model. No local execution of plans |
| sorta-testkit, xtask | Fixtures, fake adapters, subprocess drivers, release and test commands | Dev or tooling only. Keep fault injection out of release artifacts |

Use a virtual workspace, pinned Rust toolchain, locked builds, explicit default members for non-GUI targets and CI checks on the Cargo dependency graph. Start with serde/serde_json for DTOs, clap for parsing, ratatui/crossterm for terminal review, a bounded worker pool and channels for scans, and Rust bindings to platform APIs. Confirm YAML, regex and glob behavior with fixtures before choosing libraries. Preserve original bytes alongside parsed documents. Do not silently drop unsupported rules. Keep native paths lossless internally and fail visibly on unrepresentable v1 names or ambiguous display collisions.

### Rune integration decision

[Upstream Rune](https://github.com/anomalyco/rune#add-it) is pre-release and recommends pinning a full dev commit. Record the tested SHA, toolchain, license notices and platform requirements in the first spike. Use one identical git URL and revision across Rune dependencies, including [headless tools](https://github.com/anomalyco/rune#use-it-with-your-agent). Commit Cargo.lock. Upgrade only through a dedicated PR replaying native and headless tests. Start from [hello](https://github.com/anomalyco/rune/tree/dev/examples/hello). Keep framework types inside desktop views and adapters.

Prove the riskiest interactions first with a fake 10,000-row plan. Require virtual scrolling, stable keyed selection, accessible labels and focus, text editing with IME and undo, light/dark appearance, native menus, picker and drag/drop, and background progress without blocking input. Test a real Mac and a headless runner. Use Rust platform bindings for missing OS features. If a capability cannot be delivered, record a minimal reproducer and block that UI milestone while continuing core work. Do not silently lower the OS floor or switch frameworks.

### End-to-end behavior

1. Open a root once, establish identity and volume capabilities, resolve rules and ignore precedence, then capture a bounded snapshot. Keep secrets, config, app support, caches and root-local data separate. Never follow untrusted links to perform writes.
2. Produce an ordered immutable plan. Include parent mkdir operations, dependency edges, collision groups, fingerprints, duplicate keepers, warnings and provenance. Sort with explicit tie breakers independent of worker completion. A changed root, mode, configuration, keeper or continuation invalidates affected review state.
3. Human CLI and desktop review one stored plan. Session clients page by ID, validate a dependency-closed selection and apply with an idempotency key. One-shot machine apply and undo reconstruct a fresh plan and compare the v1 review token. A token identifies content. User approval remains a separate decision. Never accept serialized operations as authority.
4. Acquire the shared mutation lock, inspect unresolved work, revalidate root, sources, destinations, group invariants and selection under lock. Persist intent before moves. Stage and place with same-volume exclusive operations. Check identities at use. Preserve recoverable evidence across cancellation, failure or disconnect. A lost reply requires inspection or an identical retry. Never blindly launch a second transaction.
5. Present durable outcome, page history and support reviewed undo as a new transaction. Recovery rolls back incomplete work. It never resumes placement. Keep modified or conflicted evidence with actionable paths. Claim only the durability demonstrated on tested filesystems.

### Desktop state and interaction

Port the behavior of `macos/Sources/SortaKit` into a pure Rust reducer with typed events, effects and a fake clock. Key responses by session, root generation, request and plan. Drop stale results while still tracking outstanding writes through inspection. Keep blocking IO and protocol draining off the render thread. Coalesce only replaceable progress. Bound queues, timeouts and stderr. Reconnect with a fresh handshake and discard expired plan IDs.

Model disconnected, ready, analyzing, clarification, reviewing, validating, applying, rolling back, completed, failed and recovery-required states. Enable Apply only for the current valid nonempty selection. Disable double submission. Explain cancellation and recovery in place. Never optimistically show a completed file change. Preserve compact select-all with exclusions and 200-row operation pages, duplicate member paging and keeper invalidation.

Keep system window controls, draggable title area, saved-folder sidebar, Global Rules without a folder, Organize, Rules, History and Settings. Preserve ⌘O and ⌘1–3, focus restoration, keyboard-only review, screen reader announcements, accent, reduced motion and empty/loading/error views. Keep the three local actions visible. Retain provider capabilities where exposed by current interfaces. No new desktop delete action. Settings copies a safely quoted preview command for the bundled CLI. Use the repo's macOS design references when implementing views.

## Compatibility and release sequence

| Data or interface | Migration rule and required proof |
|---|---|
| CLI | Freeze actual help tree, aliases, defaults, implicit cwd, env, interactive vs redirected behavior, output channels and exit codes. Compare executable behavior when README and source differ. Document intentional changes before accepting fixture differences. |
| Machine and helper | Preserve protocol/v1/fixtures.json, request IDs, errors, pagination and one-shot JSON. Run old Swift client against Rust helper and Rust client against Go helper. Keep Contents/Helpers/sorta and sorta-engine and the app smoke flag. |
| Rules | Preserve explicit text/path, project .sorta/config, global SORTA_DIR or ~/.sorta/config and defaults. Freeze desktop resolution separately. Check revisions on save. Preserve raw YAML, shorthand, comments and unknown constructs via raw editor. |
| State | Keep bundle ID, UserDefaults keys, bookmarks, watcher choices, app support and cache roots. Read old data without rewriting on launch. A stale bookmark needs resolution before watching. Never migrate secrets to plaintext. Rebuild disposable caches in a separate namespace. |
| Transactions | Reuse root .sorta/transactions and .sorta/holding, original lock location and compatible journal encoding. Prove bidirectional history, undo, lock exclusion and interrupted recovery on the same disposable root. Preserve legacy global history and .sorta/legacy-transactions separately. Unknown versions or unjournaled staged files require inspection. |
| Permanent removal | Isolate duplicates --nuke as an explicit CLI-only irreversible operation. Determine exact old semantics with disposable fixtures. Require verified retained copy and durable intent before deletion, distinguish irreversible outcomes from undoable holding, and stop on ambiguity. Record any safety-driven compatibility change. |
| Distribution | Preserve archive names, version metadata, update lookup, ZIP permissions and existing tag vs manual macOS release separation. Replace go install guidance with tested Cargo and binary installation paths. Keep a documented bridge for existing update clients. |

**Milestones**

1. Baseline and feasibility. Freeze fixtures, benchmark the old binaries and prove Rune. No live-folder experiments.
2. Read-only vertical slice. A real folder fixture produces identical rules previews through CLI JSON, engine and Rune. Expose no enabled mutation controls in this build.
3. Transaction qualification. Allow writes only in disposable harnesses until journal compatibility, conflict, crash and cross-process suites pass. Demonstrate apply in one interface and undo in another.
4. Feature parity. Complete every queue row through integration. Compare all production paths including noninteractive commands, AI with fake transport, watcher races and bundled helpers. Any unexplained difference blocks promotion.
5. Release rehearsal. Use isolated installs, then an opt-in candidate with automatic watching initially paused until migration is verified. Quiesce both versions before switching. Test upgrade and downgrade with the same root and preferences. Run legacy recovery only on records proven compatible. Otherwise retain the matching Rust recovery binary, block mutation and provide inspection instructions. Never erase journals to downgrade.
6. Cutover. Ship only after the release gate. Keep a tagged source baseline and tested rollback artifacts. Stop promotion on data mismatch, lock failure, unexplained protocol drift or inaccessible review. Pause watchers, inspect outstanding transactions and restore the last compatible signed build. Remove old source and toolchains in a separate cleanup after a successful release cycle. Keep fixtures and regression tests permanently.
