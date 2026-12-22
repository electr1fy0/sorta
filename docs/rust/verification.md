# Verification contract

All gates below are proposed requirements for the rewrite. The xtask commands are interfaces to implement in B02, not commands available today. The queue's two test columns are minimum examples. Apply this contract to every child behavior, including internal errors, migrations and packaging.

## First executable deliverable

On the frozen baseline, build disposable copies of both helpers and the CLI. Use the existing Go tests, macOS runner and scripts/test-{engine,machine,bundled-cli}.py as specifications. Inspect script arguments and isolate HOME, SORTA_DIR, app support, caches, preferences and working directory before running. Run platform tests in disposable OS accounts or VMs where environment overrides cannot isolate native services. No real Downloads, live API calls, user Keychain or installed app replacement.

The CSV indexes top-level Go tests, fuzz functions, benchmarks and Swift test declarations. It does not enumerate subtests, Python assertions, production behaviors or executed results. B01 must expand table cases, scripts, fixtures and workflows into named contracts. Compare discovered and executed counts, including the standalone Swift runner. Track any baseline failure separately with a reproducer. Preserve expected safe behavior even where the baseline is defective.

Define one manifest entry per observable outcome in fixtures/contracts. Require ID, task, baseline reference, supported targets, preconditions, ordered actions, expected stdout/stderr/status or events, expected filesystem delta, allowed side effects, normal test IDs and adversarial test IDs. Map each old declaration to a replacement or explicitly reviewed retirement with justification. Many-to-many mappings are allowed. Fail on missing references, duplicate IDs, unmatched behaviors, disabled required tests or empty reports.

Example contract for C04, to be implemented with real binaries and a synthetic root.

| Step | Action | Required observation |
|---|---|---|
| Setup | Write report.pdf and a local rule targeting Docs. Snapshot root, sibling canary and state dirs | No destination or transaction exists |
| Normal | Preview, inspect mkdir and move, confirm exact token, query history, preview undo and confirm its distinct token | Each invocation returns one JSON object. One commit and linked undo. Original bytes restored. No unexpected path changes |
| Adversarial | Start fresh. After preview replace report.pdf with different bytes at the same path. Apply old token | Nonzero exit and exact baseline error code. Replacement intact. No placement or committed transaction. New preview required |
| Race | Repeat with replacement after validation at the stage barrier | No overwrite or silent success. Account for all bytes, report conflict and preserve required recovery evidence |

## Required assertions for each behavior

- Exercise success, empty/no-op, minimum, maximum, just outside each limit, invalid input, IO failure and cancellation wherever applicable. Every outcome needs explicit assertions. For stateful actions test duplicate, stale and out-of-order events. Document inapplicable dimensions per contract.
- Pair every allowed action with an attempted forbidden one. Assert error code, terminal state, absence of unintended effects and continued usability. Test a deliberately broken implementation or injected fault to show critical assertions actually fail.
- Run reference and candidate on equivalent fresh fixtures. Compare exact JSON types, missing/null/empty, ordering where observable, bytes for format-sensitive output, exit status, prompts and tree changes. Normalize only recorded volatile values such as temp prefix, generated IDs and time, preserving relationships through a bijection. Never mask order, selection, warnings, error codes, review tokens or path differences. Use the same physical root and controlled metadata for identity-sensitive comparisons.
- Snapshot relative path, type, content digest, identity where meaningful, mode, links and relevant metadata before and after each operation. Inspect .sorta, staged content, holding, app state and an outside sentinel separately. Log attempted writes as well as final trees. Preview and dry run may only touch explicitly allowed state such as the duplicate cache. A rejected request creates no user changes. A failed in-flight operation must restore or account for each item.
- Fixtures use generated names and deterministic clocks, randomness, barriers and provider responses. Capture seeds, schedule, minimized input and sanitized traces on failure. Bound memory, concurrency, runtime and output per case. A timeout, panic, unexpected network access, secret in output, retry-only pass or missing test artifact fails the gate.

## Deep suites

**Path and data integrity.** Run real FS tests on case-sensitive and insensitive APFS, Linux local storage and NTFS. Exercise unsupported volumes and read-only mounts. Include non-UTF-8 where allowed, normalization pairs, long paths, leading dash, bidi/control characters, trailing dots/spaces, Windows reserved names, alternate separators, junctions, hard links and symlinked ancestors. Swap root, parent, source and destination between check and use with barriers. Check every managed operation including config save and rollback. Prove no external canary changed. Require a tested cross-process lock on Windows before enabling writes there. Record differences from the old in-process fallback.

**State machine and fault injection.** Generate small trees and legal/illegal plans. Compare to an independent map-based reference model. For any successful reversible apply followed by unchanged undo, original file contents and paths must match. Every committed move consumes exactly one source. Every duplicate group retains a verified copy. Unselected paths never change. Permuting scheduling must preserve the reviewed plan. Exercise allowed and forbidden edges for prepared, staging, placing, committed, rolling_back, recovered, rolled_back and needs_attention. Verify rejected transitions leave durable state unchanged.

For each operation index in single, multi, swap, nested directory, holding and undo fixtures, inject both a returned error and abrupt subprocess termination before and after intent writes, flushes, stage, mkdir, placement, rmdir, commit, rollback-to-stage, restore and created-directory cleanup. Include short writes, full disk, permission loss and corrupted final record. Restart from disk in a new process. Inspect, recover, interrupt recovery and recover again. Before commit require safe rollback or attention with every byte accounted for. After commit require one committed result even if the reply was lost. Never infer ownership from a filename alone. Test same and different roots with concurrent app, CLI and automation sessions. A crash test is not a power-loss guarantee.

**Protocol and automation.** Build a positive and negative transcript for each of hello, cancel, shutdown, plan, operations, duplicate_groups, duplicate_members, validate, apply, history, undo_plan, inspect, recover, transaction_operations, auto_sort, default_config, config, save_config and validate_config. Run against both server entry points. Exercise byte-at-a-time input, multiple frames, CRLF, missing newline, duplicate JSON keys, excessive nesting, unknown fields, wrong version, request ID reuse, 1 MiB boundary including delimiter, bounded progress and terminal delivery under backpressure. Match baseline acceptance rules. Verify one terminal event per accepted request, valid sequencing, prompt cancellation, no deadlock and no orphan helper.

For one-shot commands assert clean stdout even on parse errors. Test rules, preview, history, apply and undo with and without TTY. Reproduce cmd/review_token.go byte encoding including Go JSON escaping, field order, newline, nulls, warning order, root fingerprint, undo link, group renumbering, dependency indices and normalized holding prefix. Cross-check old preview to new apply and reverse on an unchanged root. Mutate each meaningful input individually. A mismatch requires fresh review. For serve, test include and all/exclude across pages, dependency closure, session expiry, retry identity and cancellation around commit. No client-supplied path list can bypass planning.

**CLI, AI and UI.** Generate command tests from the frozen help tree, including aliases and flag placement. Drive terminal review with arrows, j/k, Space, a, Enter, q, Escape and Ctrl+C. Verify terminal modes after failure. Fake provider tests inspect outbound fields, ensure only authorized metadata leaves the process and keep prompt-like filenames inert. Reject invalid continuations, oversize responses and unsafe proposals. Place unique fake secrets in provider errors and scan logs, UI, histories and failure artifacts for leakage.

For each desktop state test reducer transitions, then drive actual Rune events using stable keys. Assert tree roles, focus, selection, enabled controls, visible errors and effect counts. Compare pinned-font screenshots for clipping and layout in light/dark, narrow/wide and large text. Require reviewed diffs. Exercise native window controls, keyboard-only navigation, VoiceOver, drag/drop, clipboard quoting, bookmarks, menus, IME and signed helper launch on macOS. Record manual evidence for OS behavior headless tests cannot cover. Verify watcher boundaries just before and at five seconds using a fake clock plus real filesystem notifications.

## CI and release gates

| When | Proposed command | Required evidence |
|---|---|---|
| Per task | cargo xtask verify --task C04 | Resolve dependencies, run paired cases and affected consumers, produce human summary and JSON with per-case IDs and outcomes |
| Every PR | cargo xtask verify --pr | Locked format, clippy with warnings denied, dependency and license checks, unit, integration, PTY, deterministic property tests, differential corpus, crash smoke, headless Rune and native platform jobs |
| Nightly and before release | cargo xtask verify --deep | Full fault matrix, randomized schedules, sanitizer or Miri checks where supported, fuzz, mutation testing, scale and mixed-version tests |
| Candidate | cargo xtask verify --release | All previous checks on candidate revision, full inventory reconciliation, signed artifacts, install/rollback logs and native accessibility sign-off |

Proposed initial thresholds, calibrated once in B01 with recorded hardware and fixtures.

- Require 100% mapped contracts with passing normal and adversarial cases, all enumerated mutation and recovery transitions exercised, and zero unexplained differential failures. Require at least 95% changed executable line coverage and 90% per production crate. Publish exclusions with reasons. Coverage never substitutes for a missing invariant.
- Run at least 1,000 deterministic examples per core property on PRs. Fuzz path, YAML, shorthand, ignore, provider, frame, journal, selection and token inputs for 10 minutes per target nightly. Replay all minimized seeds on PRs. Require zero surviving non-equivalent mutations of containment, no-replace, consent, keeper, locking, commit and recovery guards.
- Benchmark 1k moves and 10k/100k entry scans, cold/warm duplicate cache, history paging, startup, cancel latency and review scrolling. Compare five-run medians on the same host. Block regressions over 10% in elapsed time or peak RSS until investigated and explicitly accepted. Set absolute UI latency and resource ceilings in B03 from the real Mac trial. Fail unbounded queues or full-plan copies per page regardless of median.
- Keep untrusted PRs credential-free. Run Developer ID, notarization, stapling, Gatekeeper and clean downloaded-DMG tests in a protected release job. Verify nested signatures, bundle identity, executable bits, helper versions and CLI archive checksums. Missing credentials leave distribution unverified. Keep public publishing separate from verification.
