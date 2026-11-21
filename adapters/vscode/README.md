# Harness Atlas - VS Code extension

A spatial map of your codebase, inside the editor. The extension shells to `swe-harness graph` on
the open workspace and renders the result (packages, zooming down to files, then their constructs)
in a webview. The binary does all the analysis; the extension only runs it and draws the output -
the JSON export is the seam (ADR 0006).

## Prerequisites

- The `swe-harness` binary on your `PATH` (or set `swe-harness.binary` in settings to its path).
- Node.js and npm, to build the extension.

## Build and run

```sh
cd adapters/vscode
npm install
npm run compile
```

Then open this folder in VS Code and press `F5` to launch an Extension Development Host. In that
window, open your project folder and run the command palette entry **Harness Atlas: Open Codebase
Map**.

## What it shows

- **Packages**: each directory as a node, wired by weighted import edges - the architecture at a
  glance. Click a package to open its files.
- **Files**: the module tree inside a package. Select a file to see its constructs, what it
  imports (with the specific symbols it uses), and what imports it.

All of it is generated from source and resolves only to files that exist - nothing is inferred.

## Settings

- `swe-harness.binary` - path to the `swe-harness` binary (default: `swe-harness`).

## Status

First cut: on-command, builds from source via `F5`. Not yet: live refresh on save, esbuild
bundling, and marketplace packaging.
