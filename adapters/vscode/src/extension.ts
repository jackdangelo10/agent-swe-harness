// Harness Atlas VS Code extension: run `swe-harness graph` on the open workspace and render it as a
// reference explorer in a webview panel - drill packages -> files -> symbols, then a focus graph of
// a symbol's references (what uses it / what it uses) with its doc comment. The extension owns no
// analysis of its own; the JSON export (schema v4, including references) from the binary is the
// seam (ADR 0006). It posts that JSON to the webview, which renders it, and a file-system watcher
// re-runs the graph when a source file is saved so the map stays live.

import { execFile } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";
import { promisify } from "node:util";
import * as vscode from "vscode";

const execFileAsync = promisify(execFile);

/** The largest graph JSON we accept from the binary (generous, for big repos). */
const MAX_OUTPUT_BYTES = 64 * 1024 * 1024;

/** Debounce window (ms) for coalescing a burst of saves into one graph regeneration. */
const REFRESH_DEBOUNCE_MS = 400;

/** Source extensions the index supports; a save to one of these triggers a live refresh. */
const WATCHED_GLOB = "**/*.{rs,py,gd}";

/**
 * Activate the extension by registering the "open codebase map" command.
 *
 * @param context - the extension context, used to own the command's lifetime and locate assets.
 */
export function activate(context: vscode.ExtensionContext): void {
  const command = vscode.commands.registerCommand("swe-harness.openGraph", () => {
    void openGraph(context);
  });
  context.subscriptions.push(command);
}

/** Deactivate the extension. The registered command is disposed via the context subscriptions. */
export function deactivate(): void {
  // Nothing to tear down: all disposables are owned by the extension context.
}

/**
 * Generate the graph for the open workspace and show it in a webview, reporting any failure.
 *
 * @param context - the extension context, used to read the webview asset.
 */
async function openGraph(context: vscode.ExtensionContext): Promise<void> {
  const root = workspaceRoot();
  if (root === undefined) {
    void vscode.window.showErrorMessage("Harness Atlas: open a folder to map.");
    return;
  }
  try {
    // Fetch the file-level graph and the package rollup from the binary.
    const files = await runGraph(root, []);
    const packages = await runGraph(root, ["--packages"]);
    showPanel(context, root, files, packages);
  } catch (error) {
    void vscode.window.showErrorMessage(`Harness Atlas: ${describeError(error)}`);
  }
}

/**
 * The first open workspace folder's filesystem path.
 *
 * @returns the folder path, or `undefined` when no folder is open.
 */
function workspaceRoot(): string | undefined {
  const folders = vscode.workspace.workspaceFolders;
  return folders !== undefined && folders.length > 0 ? folders[0].uri.fsPath : undefined;
}

/**
 * Run `swe-harness graph` under `root` with extra arguments and parse its JSON stdout.
 *
 * @param root - the workspace folder to scan, used as both the scan path and the working directory.
 * @param args - extra arguments appended after the scan path (for example `--packages`).
 * @returns the parsed JSON value the binary printed.
 */
async function runGraph(root: string, args: string[]): Promise<unknown> {
  const binary = vscode.workspace.getConfiguration("swe-harness").get<string>("binary", "swe-harness");
  const result = await execFileAsync(binary, ["graph", root, ...args], { cwd: root, maxBuffer: MAX_OUTPUT_BYTES });
  return JSON.parse(result.stdout) as unknown;
}

/**
 * Create the webview panel, hand it the graph once it is ready, and keep it live on save.
 *
 * @param context - the extension context, used to locate the webview HTML asset.
 * @param root - the workspace folder, watched for source saves to regenerate the graph.
 * @param files - the initial file-level graph JSON.
 * @param packages - the initial package-level graph JSON.
 */
function showPanel(context: vscode.ExtensionContext, root: string, files: unknown, packages: unknown): void {
  const panel = vscode.window.createWebviewPanel("sweHarnessAtlas", "Harness Atlas", vscode.ViewColumn.Active, {
    enableScripts: true,
  });
  const nonce = makeNonce();
  panel.webview.html = renderHtml(context, panel.webview, nonce);
  // The webview posts "ready" once its script is live; only then is the data guaranteed to arrive.
  panel.webview.onDidReceiveMessage((message: { type?: string }) => {
    if (message.type === "ready") {
      // Report rather than drop a failure to deliver the data to the webview.
      panel.webview.postMessage({ type: "graph", files, packages }).then(undefined, (error: unknown) => {
        void vscode.window.showErrorMessage(`Harness Atlas: ${describeError(error)}`);
      });
    }
  });
  watchForRefresh(panel, root);
}

/**
 * Watch the workspace for source saves and re-post a freshly generated graph to the panel.
 *
 * Saves are debounced so a burst collapses into one regeneration, the watcher is disposed with the
 * panel, and a regeneration failure is surfaced once (repeats of the same error are not re-shown). A
 * monotonic generation counter drops a regeneration whose result arrives after a newer one started,
 * so a slow scan can never overwrite a fresher graph with stale data, and a result that resolves
 * after the panel is disposed is dropped rather than posted to a dead webview.
 *
 * @param panel - the webview panel to refresh and whose lifetime bounds the watcher.
 * @param root - the workspace folder to watch and scan.
 */
function watchForRefresh(panel: vscode.WebviewPanel, root: string): void {
  const watcher = vscode.workspace.createFileSystemWatcher(new vscode.RelativePattern(root, WATCHED_GLOB));
  let timer: ReturnType<typeof setTimeout> | undefined;
  let lastError = "";
  let latest = 0;
  let disposed = false;
  const report = (error: unknown): void => {
    // Surface a failure once; an identical message on every save would be noise.
    const message = describeError(error);
    if (message !== lastError) {
      lastError = message;
      void vscode.window.showErrorMessage(`Harness Atlas: ${message}`);
    }
  };
  const refresh = (): void => {
    if (timer !== undefined) {
      clearTimeout(timer);
    }
    timer = setTimeout(() => {
      const generation = (latest += 1);
      regenerate(root).then((graph) => {
        // Drop this result if the panel is gone, or if a newer save started after this scan began.
        if (disposed || generation !== latest) {
          return;
        }
        lastError = "";
        panel.webview.postMessage({ type: "graph", ...graph }).then(undefined, report);
      }, report);
    }, REFRESH_DEBOUNCE_MS);
  };
  watcher.onDidChange(refresh);
  watcher.onDidCreate(refresh);
  watcher.onDidDelete(refresh);
  panel.onDidDispose(() => {
    disposed = true;
    watcher.dispose();
    if (timer !== undefined) {
      clearTimeout(timer);
    }
  });
}

/**
 * Regenerate the graph and package rollup for `root`.
 *
 * @param root - the workspace folder to scan.
 * @returns the fresh file-level graph and package rollup to post to the webview.
 */
async function regenerate(root: string): Promise<{ files: unknown; packages: unknown }> {
  const files = await runGraph(root, []);
  const packages = await runGraph(root, ["--packages"]);
  return { files, packages };
}

/**
 * Read the webview HTML asset and inject the CSP nonce and source.
 *
 * @param context - the extension context, used to resolve the asset path.
 * @param webview - the target webview, whose `cspSource` scopes the content security policy.
 * @param nonce - the per-open nonce that the inline script must carry.
 * @returns the HTML string for the webview.
 */
function renderHtml(context: vscode.ExtensionContext, webview: vscode.Webview, nonce: string): string {
  const assetPath = path.join(context.extensionPath, "media", "graph.html");
  const template = fs.readFileSync(assetPath, "utf8");
  return template.replace(/{{nonce}}/g, nonce).replace(/{{cspSource}}/g, webview.cspSource);
}

/**
 * Build a random nonce for the webview content security policy.
 *
 * @returns a 32-character alphanumeric nonce.
 */
function makeNonce(): string {
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
  let nonce = "";
  for (let index = 0; index < 32; index += 1) {
    nonce += alphabet.charAt(Math.floor(Math.random() * alphabet.length));
  }
  return nonce;
}

/**
 * Describe an unknown thrown value as a message string.
 *
 * @param error - the caught value.
 * @returns a human-readable message.
 */
function describeError(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
