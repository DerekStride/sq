# SQ operation contract, version 1

`queue::Store` is the backend-neutral CLI boundary. The public `Queue` API implements JSONL storage. A future HTTP implementation must provide these domain operations without exposing backend SQL or files. Today HTTP fails before opening storage. The [shared SQLite protocol](shared-sqlite.md) is independent of these task semantics.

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
