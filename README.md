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

1. Download the [latest version](https://github.com/DerekStride/sq/releases/latest) for your architecture.
2. Copy the single `sq` file into your preferred directory (e.g. `~/.bin`)
3. Make sure that directory is in your `$PATH`

## Install `sq` agent skills

You can install this repo as a plugin source to get the `sq` skills.

### Pi

```bash
pi install https://github.com/DerekStride/sq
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

By default, `sq` first looks for the nearest `.sift/remote.json`. When present, task commands read and conditionally replace that hosted `issues.jsonl`. Otherwise, it discovers the nearest existing local `.sift/issues.jsonl` within the current git worktree and falls back to `<cwd>/.sift/issues.jsonl`.

Override queue selection with:

- `-q, --queue <PATH>` — force a local queue
- `SQ_QUEUE_PATH=<PATH>` — override the local path
- `--remote <QUEUE_ID>` or `SQ_REMOTE_QUEUE=<QUEUE_ID>` — select a hosted queue
- `--remote-server <URL>` or `SQ_REMOTE_SERVER=<URL>` — override the hosted server

### Commands

- `sq add` — create a single task
- `sq collect` — create many tasks from piped stdin
- `sq list` — list tasks
- `sq show <id>` — show task details
- `sq edit <id>` — edit task fields/sources
- `sq close <id>` — mark task as closed
- `sq rm <id>` — remove task
- `sq auth login` — authenticate with the hosted sq service
- `sq auth status` — show the authenticated hosted-service identity
- `sq remote create --name <NAME>` — create and select a hosted queue
- `sq remote list` — list accessible hosted queues
- `sq remote use <QUEUE_ID>` — select an existing hosted queue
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

# Authenticate with the hosted sq service
sq auth login
sq auth status
```

### Hosted-service authentication

`sq auth login` starts a browser-based device authorization flow against `https://sq.stride.host`. The resulting API token is stored in the operating system keychain. Use `--no-browser` when authenticating over SSH or when the browser is on another device.

```bash
sq auth login
sq auth login --no-browser
sq auth status
```

Use `--server <URL>` for a development or self-hosted server. HTTP is accepted only for localhost. `SQ_TOKEN` overrides the stored credential for automation. `SQ_CREDENTIALS_FILE` selects an explicit file-backed credential store for headless or test environments; protect that file because it contains the plaintext API token.

### Hosted queues

After authenticating, create a queue for the current project:

```bash
sq remote create --name "My project"
sq remote share collaborator-github-login --role editor
sq add --title "First shared task"
sq list
```

`remote create` writes `.sift/remote.json`; task commands in that directory and its descendants then use the hosted queue automatically. Commit this file when collaborators should use the same queue. `sq remote list` shows queues available to the authenticated user, `sq remote use <QUEUE_ID>` selects an existing queue, and `sq remote share <GITHUB_LOGIN>` grants viewer or editor access. A collaborator must sign in once before they can be added.

All queue parsing and mutations remain local. A mutating command downloads the complete `issues.jsonl`, computes the replacement locally, and uploads it with the original ETag. If another client writes first, the command fails without overwriting remote data and saves both versions under `.sift/conflicts/`.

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

# Run all tests (unit + integration)
cargo test

# Run only integration tests
cargo test --test cli_integration
cargo test --test queue_parity
```

## FAQ

### Where's the queue?

The initial design was meant to manage a queue for [`sift`](https://github.com/derekstride/sift) a Human-in-the-loop review tool I was building. That model stopped making sense pretty quickly as the tool evolved. The current tool is better understood as a lightweight task list with structured sources, filtering, and dependency state.

The name stuck because it was short, memorable, and already embedded in the CLI (`sq`, `-q`, `--queue`). Keeping the name does not mean `sq` is trying to be a literal FIFO queue.
