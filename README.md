# sorta

A native SwiftUI macOS app is available in this repository. Build it with
`./scripts/build-macos.sh`, then open `dist/macos/Sorta.app`. See
[native macOS development](docs/macos-development.md) for the workflow, tests,
recovery, and signing instructions.

`sorta` is a blazing-fast, safety-first CLI file organization tool that combines rule-based sorting, content-hash deduplication, and LLM-powered agentic capabilities. It categorizes files, intelligently renames them, solves natural language organization goals, and removes duplicates with atomic transactional rollback.

---

## Key Features

- **Rule-based Sorting:** Categorize files by extension, keyword matching, or regular expressions.
- **Natural Language Goals:** Describe your target folder structure in plain English (`sorta goal`) and let the autonomous planner organize it.
- **Intelligent Renaming:** Rename messy downloads, screenshots, or logs using Groq LLMs or deterministic casing transforms (`snake`, `kebab`, `camel`, `pascal`, `title`).
- **Fast Content Deduplication:** Identifies true duplicate files using a two-phase hashing algorithm (8 KB header probe + full SHA-256) with persistent caching.
- **Complete Safety Guarantees:**
  - **Dry Run Mode:** Preview all intended file actions without touching disk (`--dry-run`).
  - **Interactive TUI:** Review and toggle individual operations interactively before applying them.
  - **Atomic Staging & Rollback:** Operations are staged inside `.sorta/transactions/`. If any step fails, changes automatically roll back.
  - **Instant Undo:** Revert previous sort/rename/dedupe transactions (`sorta undo`).
- **Rich Configuration Hierarchy:** Project-local (`./.sorta/config`), global (`~/.sorta/config`), or command-line inline rules with YAML and shorthand syntax.
- **Full Ignore Engine:** Honors `.sortaignore`, `.gitignore`, and configuration ignore rules with negation support (`!pattern`).

---

## Installation

### Via Go Install

```bash
go install github.com/electr1fy0/sorta@latest
```

### Build from Source

```bash
git clone https://github.com/electr1fy0/sorta.git
cd sorta
go build -o sorta .
```

### Self-Update

Keep `sorta` updated to the latest GitHub release directly:

```bash
sorta update
```

*(When running in an interactive terminal, `sorta` also automatically checks for updates in the background).*

---

## Environment Variables

| Variable | Description | Default |
| :--- | :--- | :--- |
| `GROQ_API_KEY` | API key required for LLM features (`agent`/`goal`, `rename`). | *None* |
| `GROQ_BASE_URL` | Base URL for OpenAI-compatible LLM endpoint. | `https://api.groq.com/openai/v1/` |
| `SORTA_DIR` | Directory used for global config and transaction logs. | `~/.sorta` |
| `EDITOR` / `VISUAL` | Preferred editor launched by `sorta config edit`. | System default (`vim` or `notepad`) |

---

## Interactive TUI Controls

When running in an interactive terminal without `--dry-run`, `sorta` launches a terminal user interface (built with Bubble Tea) allowing you to review and filter operations before applying them:

| Key | Action |
| :--- | :--- |
| `↑` / `k` | Move cursor up |
| `↓` / `j` | Move cursor down |
| `Space` | Toggle selection of the highlighted operation |
| `a` | Toggle all operations on / off |
| `Enter` | Confirm and apply selected operations |
| `q` / `Esc` / `Ctrl+C` | Abort and cancel without making any changes |

---

## Usage & Command Reference

### Global Flags

All commands accept the following global flags:

- `--dry-run`: Preview planned operations without applying changes to disk.
- `--config-path <path>`: Explicit path to a custom configuration file.
- `--recurse-level <int>`: Maximum recursion depth for directory traversal (default: `1024`).

---

### 1. Rule-Based Sorting (`sort`)

Sorts files into subdirectories according to configured rules.

**Aliases:** `sort`, `s`, `organize`

```bash
# Sort a directory using resolved config
sorta sort ./Downloads

# Dry-run preview
sorta sort ./Downloads --dry-run

# Inline YAML rules (supports \n literals)
sorta sort ./Downloads --inline "rules:\n  - folder: Images\n    keywords: [.jpg, .png]\n  - folder: Docs\n    keywords: [.pdf]"
```

---

### 2. Agentic Goals (`agent` / `goal`)

Executes complex directory reorganization instructions using an autonomous LLM planner.

**Aliases:** `agent`, `goal`

```bash
# Organize messy folders by context and purpose
sorta goal ./Projects "Group files by project name and file type, keeping tests next to source"

# Provide extra guidance hints
sorta agent ./Downloads "Group invoices by vendor and year" --names "AcmeCorp, Globex, Initech"

# Use hints from a file
sorta agent ./Photos "Group vacation photos by city" --names-file ./cities.txt

# Specify custom planner model and step budget
sorta agent ./Data "Normalize structure" --model "openai/gpt-oss-20b" --max-steps 12
```

**Flags:**
- `--model <string>`: Planner model to use (default: `openai/gpt-oss-20b`).
- `--max-steps <int>`: Maximum tool-call reasoning rounds (default: `8`).
- `--names <strings>`: Extra labels or hints to guide the planner.
- `--names-file <path>`: File containing one hint per line.

---

### 3. File Renaming (`rename`)

Renames files using LLM context or deterministic casing transforms.

**Aliases:** `rename`, `rn`

```bash
# Transform file names to kebab-case
sorta rename ./scripts --case kebab

# Transform to snake_case, camelCase, PascalCase, or Title Case
sorta rename ./src --case snake
sorta rename ./src --case camel
sorta rename ./src --case pascal
sorta rename ./docs --case title

# AI-assisted renaming with examples/hints
sorta rename ./Screenshots --names "dashboard, login-flow, error-modal"

# Read rename hints from a file
sorta rename ./receipts --names-file ./vendors.txt
```

**Flags:**
- `--case <type>`: Case transformation: `snake`, `kebab`, `camel`, `pascal`, `upper`, `lower`, `title`.
- `--model <string>`: Rename model to use (default: `openai/gpt-oss-20b`).
- `--names <strings>`: Extra labels or examples to guide renames.
- `--names-file <path>`: File containing one extra rename hint per line.

---

### 4. Deduplication (`duplicates`)

Scans for identical files using fast content hashing.

**Aliases:** `duplicates`, `dupl`, `dedupe`, `dd`

```bash
# Find and review duplicate files (prompts before action)
sorta duplicates ./Photos

# Automatically move duplicates to transaction storage and delete them
sorta duplicates ./Photos --nuke
```

**Flags:**
- `--nuke`: Immediately stage and remove duplicate files without manual confirmation.

---

### 5. Undo & History (`undo`, `history`)

Track and revert filesystem modifications safely.

**Undo Aliases:** `undo`, `u`, `revert`  
**History Aliases:** `history`, `log`, `ls`

```bash
# Undo the last operation performed in a directory
sorta undo ./Downloads

# View history table
sorta history

# View compact one-line history
sorta history --oneline
```

---

### 6. Configuration (`config`)

Manage local or global sorting rules and ignore patterns.

**Aliases:** `config`, `conf`, `cfg`, `settings`

```bash
# Initialize a local project config in ./.sorta/config
sorta config init .

# List all active rules, ignore patterns, and warnings
sorta config list

# Open the config file in your $EDITOR
sorta config edit

# Display the resolved config file path
sorta config path

# Append a rule to the active config
sorta config add "Archives = .zip, .tar.gz, .rar"

# Remove a rule by destination folder name
sorta config remove Archives
```

---

### 7. Diagnostics & Utilities

```bash
# Display the top 5 largest files in a directory
sorta large ./Videos
# Aliases: large, lrg, top, big

# Check if a file or folder is ignored and print the matching rule
sorta check-ignore ./temp/cache.tmp
sorta check-ignore ./Downloads ./Downloads/temp/cache.tmp

# Display version information
sorta version
```

---

## Configuration Syntax

`sorta` supports both modern YAML configuration and concise shorthand syntax.

### Modern YAML Format (`config.yaml` or `.sorta/config`)

```yaml
rules:
  # Extension and keyword matching
  - folder: Documents
    keywords: [.pdf, .docx, invoice, "!draft"]
    priority: 10

  # Regular expression matching
  - folder: Code/Go
    regex: ["\\.go$"]

  # Match all keywords simultaneously
  - folder: Financials/Tax
    keywords: [tax, 2025, .pdf]
    match: all

  # Fallback rule for unmatched files
  - folder: Miscellaneous
    catch_all: true

# Ignore patterns (Git-style globbing)
ignore:
  - "node_modules/**"
  - "*.tmp"
  - ".git/**"
  - "!important.tmp"
```

### Shorthand Format

```text
Documents = .pdf, .docx, invoice, !draft
Code = .go, .rs, .py
Images = .jpg, .png, .gif
Archives = .zip, .tar.gz
Others = *

!node_modules
!*.tmp
```

- **Prefix `!` on keywords:** Negates the keyword match (e.g. `!draft`).
- **Prefix `!` on line:** Declares an ignore glob pattern.
- **Wildcard `*`:** Catch-all folder for files not matching previous rules.

---

## Architecture

`sorta` is built around modular, decoupled components designed for testability, speed, and safety:

- **Discovery & Ignore Engine (`internal/ignore`):** Fast directory walking respecting `.sortaignore`, `.gitignore`, and config rules.
- **Content Hasher (`internal/hash`):** Two-tiered hashing strategy (partial header probe + SHA-256) with persistent disk-backed cache.
- **Sorter Pipeline (`internal/sorter`, `internal/rename`, `internal/dupl`):** Implements `core.Sorter` for rule classification, AI renaming, and deduplication.
- **Agentic Planner (`internal/agent`):** Tool-calling planner executing autonomous file organization tasks.
- **Transactional Executor (`internal/ops`):** Two-phase staging execution ensuring atomic operations and deterministic rollback upon error.
- **Interactive TUI (`internal/tui`):** Bubble Tea terminal review interface for selective operation execution.

---

## Testing & Coverage

The repository maintains an extensive automated test suite with hermetic in-memory execution:

```bash
# Run all unit tests with statement coverage
go test ./... -cover
```

Package Coverage Highlights:
- `github.com/electr1fy0/sorta` (root): **100.0%**
- `internal/llm`: **100.0%**
- `internal/rename`: **98.5%**
- `internal/tui`: **98.9%**
- `internal/sorter`: **97.9%**
- `internal/agent`: **96.7%**
- `internal/dupl`: **93.9%**
- `internal/config`: **93.6%**
- `internal/core`: **93.4%**
- `internal/hash`: **92.4%**
- `internal/ignore`: **91.8%**
- `internal/ops`: **90.1%**
- `cmd`: **82.0%** (93.3% of statement functions)

---

## License

MIT License. See [LICENSE](LICENSE) for details.
