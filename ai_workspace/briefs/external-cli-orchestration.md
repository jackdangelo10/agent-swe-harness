# Brief: external-CLI offload + input token optimization + seamless upgrade

## Understanding (the request)
Optimize the user's limited Claude usage by routing work down a quality ladder -
Claude > codex > antigravity > ollama - sending tasks that "no model can get wrong" (file
moves, commits/pushes, running tests, reorganizing, reports, simple commands) to the cheapest
*available* executor, choosing a model level per task, and spending the lower tools' limits first;
falling back up the ladder when a tool is absent. Keep reasoning / complex design / real coding on
Claude. Separately: deterministically shrink the user's typed input into "modelese" (cheapest
token form, same instructions), possibly via a cheaper tool. And: `init` must work seamlessly on any
repo, including one with a previous harness version, with no regressions.

## Findings (grounded on this machine, 2026-12-09)
- `codex` installed with `codex exec` (headless) + `codex review`. Scriptable. OpenAI, separate limits.
- `agy` installed (`~/.local/bin/agy`) = **Google Antigravity's headless CLI** (`antigravity-cli`,
  antigravity.google/product/antigravity-cli). Fully scriptable: `-p/--print`, `--model`, `--effort`,
  `--output-format json`, `--json-schema`, `--dangerously-skip-permissions`, `--agent`, `--mode`. So
  the user's intended "antigravity" tier IS orchestratable (earlier "it's only an IDE" was wrong).
- `gemini` installed (Google CLI, scriptable, `-p`) - an additional tier below antigravity if wanted.
- `ollama` installed but zero models pulled - unusable until `ollama pull <model>`.
- `claude` installed. The Claude Code Agent tool spawns **Claude** subagents only (model override
  fable/haiku/sonnet/opus). It CANNOT spawn codex/gemini/ollama - those are reached only by the
  harness shelling out to their own CLIs.

## Reality-checks the request needs
1. **Orchestration = shelling to external CLIs, not the Agent tool.** Feasible for codex (`codex
   exec`), antigravity (`agy -p`), gemini (`gemini -p`), and ollama (`ollama run`, once a model is
   pulled).
2. **"Modelese" / stop-word removal is mostly a myth and risky.** BPE tokenizers do not save
   meaningful tokens from dropping stop words, and rewording instructions can change their meaning -
   a false economy that trades a few percent of tokens for correctness risk. The real, deterministic
   input levers are: prompt caching (by far the biggest; the claude-api skill covers it), stable/
   concise system prompts, not re-sending unchanged context, and trimming tool output. Recommend we
   pursue those and DROP input-rewriting, unless the user specifically wants an experiment.
3. **"Spend the lower tools' limits first" has no usage API.** There is no reliable way to read
   codex/gemini remaining quota. Best achievable: *prefer* the cheapest eligible executor for
   eligible tasks and fall back on error/refusal - not true limit-accounting.
4. **Verification still applies.** A file move / commit done by codex is still a change to the repo
   and must pass the same gate; the external executor's output cannot bypass the harness.

## Recommended architecture (for discussion, not yet built)
An **offload router**: `[offload]` config listing executors (name, headless command template, the
task kinds each may take, a per-task model level), plus a tiny classifier the ORCHESTRATOR (Claude)
applies to decide "is this task mechanical and low-risk?" -> route to the cheapest available
executor at the chosen model level; else keep on Claude. Absent/empty executors are skipped. The
executor's result re-enters the normal gate. This keeps design judgment on Claude (where the user
said quality must live) and pushes only can't-get-wrong work down the ladder.

## Resolved decisions (user, 2026-12-09)
- [x] **Design ownership.** User chose Fable. Fable 5.2 is Anthropic's MOST capable generally
  available model (priced above Opus) - an earlier note here calling it the weakest was wrong. The
  current session already runs on Fable 5.2, so the design and build are done in-session; no
  subagent handoff is needed.
- [x] **Executor ladder.** Claude > codex (`codex exec`) > antigravity (`agy -p`) > ollama (only once
  a model is pulled), as the user originally stated. Whether `gemini -p` is an extra rung is open
  below: the user picked gemini only while wrongly told antigravity had no CLI.

- [x] **Gemini rung.** Left out.
- [x] **Offload-eligible tasks.** Git housekeeping, running and waiting on commands, file moves
  and renames, report formatting, plus anything else sensible. Added on that invitation: log
  digests and exact mechanical replacements. Git staging/commit/push need no model, so they stay
  direct commands (and keep the commit guards); what is offloaded for git is drafting the text.
- [x] **Token optimization.** Caching and concision only; no input rewriting.
- [x] **Verification.** External changes face the same gate as Claude's edits.

## Ambiguities

None open.

## Chosen approach

ADR 0012: an explicit `swe-harness offload` router (`exec` with no model; `task` walking
ollama, antigravity, codex cheapest first), configured by `[offload]`. Correction to reality-check
3 above: `agy usage` does report remaining quota; codex exposes none, so the router still falls
back on failure rather than accounting quota.

Any combination of tools works: each executor is skipped when its program is missing, has no
model for the level, or its probe fails. The codex and antigravity probes (`codex login status`,
`agy usage`) exit non-zero when signed out, and the skip message then names the sign-in command.

Seamless upgrade: measured by installing commits a52cecc and c81ab0e into throwaway repos and
re-running the new `init`. Before the fix the old rules file, generated docs, and (from c81ab0e)
the verify skill stayed stale. `init` now replaces a template only when it is byte-identical
(ignoring line endings) to a version the harness shipped (`src/commands/init/pristine.rs`, a
history kept current by a test), keeps anything edited, and recompiles generated docs from the
repo's own rules and config. After the fix both upgrades equal a fresh install and a second run
changes nothing; a customized config, rules file, and hand-written doc were kept byte-identical.
This extends the existing single-fingerprint upgrade in init, so no new concept.

Token concision audit: the harness's standing context is the generated CLAUDE.md (about 8.9 KB,
static, so cached by the client), a 590-byte SessionStart note, and a 650-byte skill. Nothing
material to cut; the savings come from `offload exec` bounding command output and `digest`.

Follow-up (user, 2026-12-09): Antigravity edits by default through a session-only command
allowlist, and its level models are resolved from `agy models` instead of pinned names.

## Affected concepts / dependencies
New concepts: OffloadRouter, OffloadConfig (clear gap; EfficiencyPolicy routes Claude models only). Reuses Sandbox, HarnessConfig, VerificationGate. Depends on external CLIs being
installed + authed; must degrade to Claude when they are absent. The "seamless upgrade" part is
largely the write-if-absent / hook-merge / self-heal / ship-the-new-data-file work already done this
session; the remaining task is an audit that `init` on an old-harness repo introduces no regressions.
