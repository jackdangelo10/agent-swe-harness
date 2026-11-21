# Harness Atlas - VS Code extension

A reference explorer for your codebase, inside the editor. The extension shells to `swe-harness
graph` on the open workspace and renders the result in a webview: drill packages to files to
symbols, then open any symbol into a focus graph of what uses it and what it uses - the Cmd+click
reference links, laid out visually - with the symbol's own doc comment as the explanation. The
binary does all the analysis; the extension only runs it and draws the output - the JSON export is
the seam (ADR 0006).

## Install (one command, all local)

From the repo, run:

```sh
bash adapters/vscode/install.sh
```

It builds and installs the `swe-harness` binary (into `~/.cargo/bin`), builds the extension and
packages `harness-atlas.vsix`, then installs that into VS Code. Nothing is published anywhere - the
`.vsix` is a local file that never leaves your machine. Reload VS Code and run **Harness Atlas: Open
Codebase Map**.

Prerequisites: a Rust toolchain (`cargo`), Node.js + npm, and the `code` CLI on your `PATH` for the
final install step (enable it from VS Code: Command Palette -> "Shell Command: Install 'code' command
in PATH"). If `code` is missing, the script still builds the `.vsix` and prints the one line to
install it by hand.

## Run from source instead (no install)

```sh
cd adapters/vscode
npm install
npm run compile
```

Then open this folder in VS Code and press `F5` to launch an Extension Development Host. In that
window, open your project folder and run **Harness Atlas: Open Codebase Map**. This needs the
`swe-harness` binary on your `PATH` (or set `swe-harness.binary` in settings to its path).

## What it shows

- **Overview**: packages, then the files inside one, then a file's symbols - drill in by clicking.
- **Focus graph**: click a symbol to center it; what uses it is on the left, what it uses on the
  right, wired with connector lines. Click any neighbor to jump (like Cmd+click go-to-reference),
  and the trail records your path. The panel shows the symbol's doc comment and module blurb.
- **References / imports toggle**: switch the focus graph between the symbol reference graph and
  the file-level import graph (which files import this one, with the symbols that cross each edge).

All of it is generated from source and resolves only to files that exist - nothing is inferred.
Colors follow your VS Code theme.

## Settings

- `swe-harness.binary` - path to the `swe-harness` binary (default: `swe-harness`).

## Live refresh

The map updates itself: saving a `.rs`, `.py`, or `.gd` file re-runs `swe-harness graph` and
re-posts it to the panel, keeping you on the symbol you were looking at. Saves are debounced so a
burst collapses into one regeneration.

## Status

Install locally with `install.sh` or run from source via `F5`; live refresh on save. Private by
design - not published to any marketplace. The `publisher` field in `package.json` is a local
placeholder used only so the packager can build the `.vsix`; it is never uploaded. Not yet: esbuild
bundling.
