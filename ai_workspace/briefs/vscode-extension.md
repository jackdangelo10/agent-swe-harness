# Brief: VS Code extension - the map in the editor

Status: implementing. No new ADR - ADR 0006 already chose "web app now, embed the same bundle in
a VS Code webview later". This is that step.
Date: 2026-11-20

## Understanding

Package the spatial map as a VS Code extension so it runs on the open workspace from the editor
(the user's Godot project included). The extension shells to `swe-harness graph` for the data and
renders it in a webview - the same packages -> files -> definitions map the Atlas demo proved.

## Scope (first increment)

- `adapters/vscode/` sub-project (consistent with `adapters/claude-code/`):
  - package.json: a `swe-harness.openGraph` command, activation, config for the binary path.
  - src/extension.ts: run `swe-harness graph <root>` and `--packages`, open a webview, hand it the
    data over a ready/post handshake with a CSP nonce.
  - media/graph.html: the two-altitude map (packages -> files -> definitions), fed by the message.
  - tsconfig.json, README.md, .gitignore (node_modules, out).

## Design decisions

- Shell to the installed `swe-harness` binary rather than reimplement parsing - the JSON export is
  the seam (ADR 0006). The binary path is configurable (`swe-harness.binary`).
- The extension TypeScript lives in the harness-checked tree and obeys the harness's own rules
  (module blurb, per-function TSDoc, no emojis, errors handled). node_modules / out are gitignored
  and excluded from the file walk, so `check` does not try to lint dependencies.
- Webview security: a CSP with a per-open nonce; scripts run only with that nonce.
- The map JS in graph.html reuses the proven Atlas layout/render approach; it is the only in-repo
  copy (the Atlas demo HTML lives in the session scratchpad, not the repo), so no duplication.

## Ambiguities

None blocking. Deferred: live refresh on file save (first cut is on-command); bundling with esbuild
and publishing to the marketplace (first cut builds with tsc and runs from source via F5).

## Dependencies

Dev-only, not installed in the repo: `@types/vscode`, `typescript`. The user runs `npm install`
in adapters/vscode/ to build. No runtime dependency is added to the Rust crate.
