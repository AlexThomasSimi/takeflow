# Security policy

## Reporting a vulnerability

Please do not open a public issue for a security problem. Report it privately
through GitHub's [private vulnerability reporting](https://github.com/storytold/takeflow/security/advisories/new)
on this repository, or by email to the maintainers listed on the organisation
profile.

Include what you did, what happened, and the version or commit you were on. A
proof of concept helps. We will confirm receipt, tell you whether we consider it
a vulnerability, and keep you posted until a fix ships.

## What Takeflow does with your machine

* It reads the folder you point it at and the duration of the media files in it,
  by running `ffprobe` — the copy you selected, one beside `takeflow.exe`, or one
  found on `PATH`.
* It renames files inside that folder. It does not move them elsewhere, and it
  does not touch files that are not part of an approved plan.
* Settings live in a JSON file in a config directory (`TAKEFLOW_CONFIG_DIR`
  overrides it for development).
* It makes no network requests. There is no telemetry, no account and no
  updater. `takeflow-mcp` speaks JSON-RPC over stdio to a local process.

## Scope

In scope: the rename path (data loss, escaping the target folder, following
symlinks or junctions out of the folder), the MCP server's request handling,
and the boundary between the window's state and `takeflow-core`.

Out of scope: vulnerabilities in `ffprobe` or in the recorder that wrote the
files, and anything that requires an attacker to already have write access to
your recordings folder.
