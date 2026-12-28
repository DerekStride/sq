# sq

`sq` is a lightweight task-list CLI with structured sources.

It manages tasks in a JSONL file. You can use it directly from the shell or instruct agents to manage them for you.

If you're coming from [Beads](https://github.com/steveyegge/beads), see [sq vs. Beads](doc/sq-vs-beads.md) for a comparison of the two tools and the trade-offs `sq` makes in favour of simplicity.

## Installation

### Homebrew

```bash
brew install derekstride/tap/sift-queue
```

### Cargo

```bash
cargo install sift-queue
```

### Manual installation

Using a package manager above is recommended so you can easily get updates, but if that is for some reason problematic you can also manually install as follows:

1. Download the archive matching your OS and CPU architecture from [GitHub Releases](https://github.com/DerekStride/sq/releases/latest). Linux builds are available for `aarch64-unknown-linux-gnu` (64-bit ARM) and `x86_64-unknown-linux-gnu` (64-bit Intel/AMD); macOS builds are available for Apple Silicon and Intel Macs.
2. Extract the archive and copy the `sq` file into your preferred directory (e.g. `~/.bin`).
3. Make sure that directory is in your `$PATH`.

## Install `sq` agent skills

You can install this repo as a plugin source to get the `sq` skills.

### Pi

```bash
pi install https://github.com/DerekStride/sq
```

### OMP

```bash
omp plugin install https://github.com/DerekStride/sq
```

### Claude

```bash
claude plugin marketplace add https://github.com/DerekStride/sq
claude plugin install sq
```

## Usage

### Queue path

> [!NOTE]
> There's no queue! See the [FAQ](#faq) section to see the origin of the name.

By default, `sq` discovers the nearest existing `.sift/issues.jsonl` within the current git worktree and otherwise falls back to `<cwd>/.sift/issues.jsonl`. Outside git repositories, it also falls back to `.sift/issues.jsonl` in the current directory.

Use `-g, --global` to select the user-global queue at `$XDG_DATA_HOME/sq/issues.jsonl`, or `$HOME/.local/share/sq/issues.jsonl` when `XDG_DATA_HOME` is unset, empty or relative. `sq` creates the queue on the first write. To select another path, use:

- `-q, --queue <PATH>`
- `SQ_QUEUE_PATH=<PATH>`

### Storage backends

SQ defaults to `filesystem` (JSONL). To share a local SQLite file with Agent Mail, Agent ID or Agent Question, put the same absolute filename in each tool’s own configuration. Any subset of tools can use the file independently.

SQ reads `$XDG_CONFIG_HOME/sq/config.toml`, falling back to `$HOME/.config/sq/config.toml` when `XDG_CONFIG_HOME` is unset, empty or relative. Both XDG fallbacks require an absolute `HOME`. A missing file is fine. Invalid TOML, unknown keys and unsupported backend names produce an error.

```toml
backend = "sqlite"

[sqlite]
path = "/absolute/path/agent-tools.sqlite3"
```

| Setting | Flag | Environment | TOML | Default |
| --- | --- | --- | --- | --- |
| Backend | `--backend` | `SQ_BACKEND` | `backend` | `filesystem` |
| Database file | `--sqlite-path` | `SQ_SQLITE_PATH` | `sqlite.path` | XDG project database |
| HTTP base URL | `--http-url` | `SQ_HTTP_URL` | `http.url` | required for HTTP |

For each setting, the flag wins over the environment, then TOML, then the default. Paths from TOML are relative to the config directory. Flag and environment paths are relative to the working directory. Only `sqlite` opens the database. A path alone leaves the selected backend unchanged. A URL alone also leaves the backend unchanged.

For an SQ v1 service on a trusted loopback connection:

```sh
export SQ_BACKEND=http SQ_HTTP_URL=http://127.0.0.1:3000
sq add --title "Review patch"
sq list --ready
```

Equivalently, set `backend = "http"` and `[http]` with `url = "http://127.0.0.1:3000"` in config.toml. One service URL selects one workspace. Local queue flags, discovery and SQLite paths cannot route a remote request. This initial transport uses plain HTTP without authentication. There is no local fallback or automatic mutation retry. After a lost response, inspect state before repeating a write. See the [operation contract](doc/queue-operations.md).

An explicit SQLite path is the exact filename and selects one queue across projects. It bypasses queue discovery, `-q`, `--global` and `SQ_QUEUE_PATH`. For example, `sq --backend sqlite --sqlite-path ./shared.db list` uses `./shared.db`.

Without an explicit database filename, `--queue` or `--global` takes precedence over `SQ_QUEUE_PATH`, then SQ uses project discovery. The data directory is `$XDG_DATA_HOME/sq` or `$HOME/.local/share/sq`.

- Explicit queue paths keep the sibling convention. For example, `-q work.jsonl` selects `work.jsonl.sqlite3`.
- `--global` uses `issues.jsonl.sqlite3` in the data directory.
- Implicit project databases use `projects/<scope>.sqlite3` in the data directory. Inside Git, SQ uses the nearest ancestor containing `.sift/issues.jsonl` within the current worktree, otherwise the worktree root. Outside Git it uses the current directory. The scope is the 32-digit hexadecimal FNV-1a 128 hash of that canonical directory’s path bytes. Linked worktrees have independent databases. Filesystem discovery still checks the main worktree as a fallback.

Moving a project or introducing a nearer queue marker can change its scope. Prior experimental project siblings are left in place. To reuse a compatible file, select it explicitly with `--sqlite-path`. Parent directories may be symlinks, but the database filename must not be one.

#### Sharing and compatibility

See the [shared SQLite protocol](doc/shared-sqlite.md) for ownership and migration rules and [SQ operations](doc/queue-operations.md) for ordering, errors and atomicity.

Use a local filesystem on a single machine. SQLite runs in WAL mode with a 15-second busy timeout and one writer at a time. Avoid network mounts. Each component owns its tables and version row. SQ uses the `sq_` namespace and version 1 in `agent_tools_schema_versions` under the agent-tools application ID `0x4147544C`. The global `user_version` stays zero.

Switching backends never imports or synchronizes tasks. SQ rejects foreign databases, experimental SQ databases and newer SQ schema versions. Choose a fresh filename or use a compatible tool version to export your data and deliberately import it into a new file. Keep the original until you verify the result.

#### Example workflow

```sh
export SQ_BACKEND=sqlite
id=$(sq add --title 'Try a local task')
sq list --ready
sq edit "$id" --claim
sq close "$id"
sq --backend filesystem list
```

On either backend, `edit --claim` changes a ready task to `in_progress` under the write lock. Only one competing claim succeeds. It can include metadata edits, but cannot change dependencies or set another status. SQ has no owner field or lease. Ordinary `--set-status` edits and `close` remain available without an owner check. If another writer changes the task while an edit is being prepared, refresh it before retrying.

### Commands

- `sq add` — create a single task
- `sq collect` — create many tasks from piped stdin
- `sq list` — list tasks
- `sq show <id>` — show task details
- `sq edit <id>` — edit task fields/sources
- `sq close <id>` — mark task as closed
- `sq rm <id>` — remove task
- `sq prime` — output `sq` workflow context for AI agents

Use `sq --help` for a full list of options.

### List views and dependencies

Dependencies are modeled with `blocked_by`. An item is considered ready when it is `pending` and none of its blocker IDs refer to another non-closed item.

Use these views intentionally:

- `sq list --ready` — actionable work only (`pending` and unblocked)
- `sq list` — default view; shows all non-closed items so blocked dependencies and `in_progress` work remain visible
- `sq list --all` — include closed items for history/auditing

When choosing the next task to start, prefer `sq list --ready`.

### Examples

```bash
# Add task with title, description, priority, and pasted source text
sq add --title "Investigate checkout exception" \
  --description "Review the pasted error report and identify the failing code path" \
  --priority 1 \
  --text "Sentry alert: NoMethodError in Checkout::ApplyDiscount at app/services/checkout/apply_discount.rb:42"

# Add source-less task
sq add --title "Refactor parser" --description "Split command logic"

# Add task with metadata
sq add --title "Triage follow-up" --description "Review support escalation" \
  --metadata '{"pi_tasks":{"escalation":"support"}}'

# Collect one task per file from ripgrep JSON
rg --json -n -C2 'OldApi.call' | sq collect --by-file \
  --title-template "migrate: {{filepath}}" \
  --description "Migrate OldApi.call to NewApi.call"

# Machine-readable output
sq add --title "Summarize support escalation" \
  --description "Emit the created item as JSON for downstream tooling" \
  --text "Customer reports checkout fails when applying a discount code on mobile Safari" --json
sq edit abc --set-status closed --json
rg --json PATTERN | sq collect --by-file --title-template "review: {{filepath}}" \
  --description "Review ripgrep matches" --json

# Merge metadata patch
sq edit abc --merge-metadata '{"pi_tasks":{"type":"bug"},"owner":"derek"}'

# Mark task as closed
sq close abc
```

## `sq collect --by-file`

`sq collect --by-file` is the bulk-ingestion command for turning search results into tasks. It reads `rg --json` output from stdin, groups results by file, and creates one task per file.

```bash
rg --json -n -C2 'OldApi.call' | sq collect --by-file \
  --title-template "migrate: {{filepath}}" \
  --description "Migrate OldApi.call to NewApi.call"
```

Plain-text `rg` output is not supported. Pass ripgrep context flags like `-n`, `-C2`, `-A2`, `-B2` to include line numbers and surrounding context in each created text source.

### What each collected task contains

For each file group, `sq collect --by-file` creates:

1. a `file` source for the filepath
2. a `text` source containing the grouped ripgrep match/context lines

### Title template variables

The default title template is `{{match_count}}:{{filepath}}`. Available variables in `--title-template`:

- `{{filepath}}` — full grouped file path
- `{{filename}}` — basename of `{{filepath}}`
- `{{match_count}}` — number of ripgrep `match` events collected for that file

## Development

```bash
# Build and run
cargo run -- --help

# Run everything, including both storage implementations
cargo test --locked --all

# Run one backend's shared specs, or narrow by operation
cargo test --locked --test filesystem
cargo test --locked --test sqlite
cargo test --locked --test sqlite spec::claims

# Run the remaining CI checks once
cargo test --locked --lib --bins --test storage --test backends
cargo test --locked --doc
```

Add behavioral specs under `tests/spec/`. The `filesystem` and `sqlite` Cargo targets compile the same CLI, queue and claim specs with an explicit backend. They use temporary queues, check the actual storage format and run independently of your shell’s `SQ_BACKEND` and `SQ_QUEUE_PATH`.

The core job runs model, JSONL and filesystem API tests in `tests/storage.rs`, and default selection, isolation and SQLite rollback checks in `tests/backends.rs`. Unit tests cover discovery and other internal helpers.

## FAQ

### Where's the queue?

The initial design was meant to manage a queue for [`sift`](https://github.com/derekstride/sift) a Human-in-the-loop review tool I was building. That model stopped making sense pretty quickly as the tool evolved. The current tool is better understood as a lightweight task list with structured sources, filtering, and dependency state.

The name stuck because it was short, memorable, and already embedded in the CLI (`sq`, `-q`, `--queue`). Keeping the name does not mean `sq` is trying to be a literal FIFO queue.
