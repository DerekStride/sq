# SQ operation contract, version 1

`queue::Store` is the backend-neutral CLI boundary. The public `Queue` API implements JSONL storage. HTTP exposes the same operations without exposing storage paths or SQL. The [shared SQLite protocol](shared-sqlite.md) is independent of these task semantics.

## Tasks and order

- Add and collect validate the batch before writing, assign unique IDs within the queue and return new pending items in input order. Empty batches fail.
- Lookup returns the stored task or no item. Display lookup and list compute `blocked` only for pending tasks with at least one existing, non-closed blocker. Missing or closed blockers do not block. A ready task is pending and unblocked.
- List hides closed tasks by default. `--all` includes history. Explicit status filters use display states. The CLI applies priority and jq filters before sorting. Default order is ascending numeric priority (unset last), creation timestamp, then ID. A custom jq sort replaces that order and `--reverse` reverses the result.
- Edit compares the expected task with the current record before applying changes. A no-op preserves the timestamp. Close retains history and is idempotent. Removal deletes a task and leaves other tasks' blocker IDs intact.

## Atomicity and errors

Claim is one guarded operation, including any accompanying edits. Under the write lock, check existence, readiness and equality with the expected task, then change the status to `in_progress`. Only one competing claimant can win. A client-side read followed by an unconditional status update would break this guarantee. Ordinary status edits are still available. SQ has no owner identity or lease.

A missing or concurrently deleted task returns no item, which the CLI reports as “Item not found”. This distinguishes deletion from a surviving task that is no longer ready. A changed task or a failed readiness check rejects the edit without writing. Refresh before retrying. Invalid input, conflicts, missing task targets and storage errors produce a nonzero CLI result. Empty lists succeed.

JSONL uses advisory file locks for cooperating processes. It skips malformed lines with warnings and does not guarantee rollback after interrupted file writes. SQLite groups task and dependency changes in one transaction with rollback on failure. A later display query may observe changes made after the write committed.

Run the same [behavioral specs](../tests/spec) with `cargo test --locked --test filesystem` and `cargo test --locked --test sqlite`.

## HTTP v1

POST JSON to the following paths relative to the base URL. The [Rust request types](../src/queue/http.rs) use SQ's existing item model. Source paths are inert task data.

| Path | Request | 200 response |
| --- | --- | --- |
| `/v1/sq/add` | items (new tasks) | created tasks |
| `/v1/sq/find` | id, display (boolean) | task or null |
| `/v1/sq/list` | ready (boolean) | all display tasks or only ready tasks |
| `/v1/sq/display` | items (tasks) | tasks with computed status |
| `/v1/sq/update` | expected (stored task), attrs | updated task or null |
| `/v1/sq/claim` | expected, attrs without status or blocker changes | claimed task or null |
| `/v1/sq/remove` | id | removed task or null |

Omit unchanged attributes. Explicit null clears priority. Errors contain `kind` and `message`: invalid input (4xx, `invalid`), stale edits or failed readiness (409, `conflict`), storage failure (500, `storage`). Read current state before deciding whether to retry.

For live conformance, run `SQ_SPEC_SERVER=/absolute/path/to/server cargo test --locked --features http-spec --test http`. The harness launches an isolated process per test with `SQ_SQLITE_PATH` and `BIND_ADDR=127.0.0.1:0`, expecting `Listening on http://127.0.0.1:<port>` as its first stderr line. Normal tests require no server.

## Size limits

A new task may use up to 1 MiB (1,048,576 bytes) of compact UTF-8 JSON,
including generated fields and escaping. Status reserves the width of
`in_progress` so a claim always fits. Existing larger tasks may stay the same
size or shrink. Removal is unrestricted. A batch may produce up to 8 MiB of
compact JSON (the array of created records), keeping the add response below
the client's 10 MiB limit. Split larger batches or reference files by path.
These checks precede persistence and never truncate content. Lists have no
aggregate task budget.
