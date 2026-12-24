---
name: sq
description: Task management CLI for task tracking and review workflows. Use when managing tasks, collecting work from search results, listing task state, or integrating with sift review loops.
license: MIT
compatibility: Requires sq CLI. Install from https://github.com/DerekStride/sq
allowed-tools: Bash(sq:*)
---

# sq

`sq` manages tasks in a JSONL file by default. Keep the selected backend consistent across commands. `--backend` overrides `SQ_BACKEND`. SQLite uses the exact file selected by `--sqlite-path`, `SQ_SQLITE_PATH` or `[sqlite].path` in SQ’s config, in that order. Without one it appends `.sqlite3` to the queue path.

To start a ready task when workers compete, use `sq edit <id> --claim` and check that it succeeded before starting work.

Run `sq prime` for usage, commands, and options.

Use `-q, --queue <PATH>` or `SQ_QUEUE_PATH` for project-specific task files.

## References

- `references/CONVENTIONS.md` — read when you need metadata conventions.
