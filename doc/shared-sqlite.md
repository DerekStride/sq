# Agent Tools shared SQLite protocol, version 1

[SQ](https://github.com/DerekStride/sq), [Agent Mail](https://github.com/DerekStride/agent-mail), [Agent ID](https://github.com/DerekStride/agent-id-cli) and [Agent Question](https://github.com/DerekStride/agent-question) can independently open the same local file. The [shared design note](https://chatgpt.com/space/page_f3293ebc374c8191ac2efd9f22193a8b) records the decisions. This protocol concerns storage only. See [SQ operations](queue-operations.md) for task behavior.

## File selection

Each tool defaults to filesystem storage. Select `sqlite` and the same exact filename in each participating tool. Use a local filesystem on one machine. SQLite supports concurrent processes with one active writer. Do not share the file over a network mount.

Use absolute XDG base directories or fall back to an absolute home directory. Resolve relative TOML filenames from the configuration directory and relative flag or environment filenames from the working directory. Canonicalize ancestors so paths such as macOS `/var` work. Reject final filename symlinks, including dangling links, and use SQLite's no-follow open flag. The canonical filename determines the WAL and shared memory paths.

## Ownership and migrations

The application ID is `0x4147544C` (AGTL). Global `user_version` stays zero. The only common table is:

```sql
CREATE TABLE IF NOT EXISTS agent_tools_schema_versions (
    tool TEXT PRIMARY KEY NOT NULL,
    version INTEGER NOT NULL CHECK (version >= 1)
);
```

| Component key | Object prefix | Initial version |
| --- | --- | --- |
| `sq` | `sq_` | 1 |
| `agent-mail` | `agent_mail_` | 1 |
| `agent-id` | `agent_id_` | 1 |
| `agent-question` | `agent_question_` | 1 |

1. Set a 15-second busy timeout and enable foreign keys on each connection. Verify ownership before changing the file or its journal mode. Only a new or zero-byte file with no schema, application ID or version can be adopted. Reject foreign IDs, allocated untagged files (even with no tables), experimental databases and nonzero global versions.
2. For initialization or migration, acquire an immediate transaction and recheck ownership and the component version. Create or migrate only the component's own objects. Commit its version row in the same transaction. Never read peer domain data, reference it via foreign keys or modify peer versions. Reject unsupported versions of the current component. A newer peer version is independent.
3. After ownership is established, enable and verify WAL outside the transaction. Concurrent first opens must tolerate contention during the mode change.
4. Validate ownership and the component version inside the operation snapshot. Writers acquire the write lock before that check. Keep transactions short and roll back failures.

There is no automatic conversion of experimental files. Keep the original intact and select a new filename or deliberately transfer data using a compatible version.
