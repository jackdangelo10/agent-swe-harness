---
name: walkthrough
description: Generate an AI walkthrough ("how does X work", "trace what happens when Y") of a system in this codebase, pinned to real constructs and validated by `swe-harness explain` so every claim links to code that exists. Use when the user asks for an explanation, tour, or trace of how part of the codebase works.
---

# Generating a walkthrough

A walkthrough is AI-authored prose that explains a system, with every step pinned to real
constructs. You write the prose (inference); the harness validates the citations against the
semantic graph (ground truth). A walkthrough that cites a construct which does not exist, or has
moved, FAILS validation - so a hallucinated explanation cannot be saved. This is the ADR 0006
separation: inference above, ground truth below.

## Procedure

1. **Settle the topic.** One system or question ("how does the verification gate work?", "what
   happens when a file is edited?"). Narrow enough that a handful of steps cover it.

2. **Get the ground truth.** Run `swe-harness graph <paths>` for the construct inventory (files,
   their definitions with lines, and import edges with the symbols that cross them), and
   `swe-harness graph <paths> --symbols` to locate a named symbol's defining file and line. Read
   the actual source for the constructs you will explain - do not infer behavior you have not read.

3. **Write the walkthrough JSON.** Ordered steps, each a heading, prose, and the constructs it
   cites. Use the exact `file`, `symbol`, and `line` the graph reports.

   ```json
   {
     "schema_version": 1,
     "title": "How the harness verifies a change",
     "summary": "One paragraph of orientation.",
     "steps": [
       {
         "heading": "The Stop hook gates the turn",
         "prose": "Plain explanation of this step, in the reader's terms.",
         "refs": [{ "file": "src/commands/hook.rs", "symbol": "stop", "line": 129 }]
       }
     ]
   }
   ```

   Rules for good citations: cite the construct each claim is actually about; prefer a `symbol`
   (and its `line`) over a bare file; one step may cite several constructs; never cite something
   you did not read.

4. **Validate, and fix until green.** Run `swe-harness explain <file> --scan <paths>`. Every
   citation must resolve. If one is flagged "not in the scanned source", "not defined", or "has
   moved", correct the `file`/`symbol`/`line` (or drop the claim) and re-run. Do not save a
   walkthrough with unresolved citations.

5. **Save it.** Write to `docs/walkthroughs/<slug>.json` (committed, human-facing). Re-running
   `swe-harness explain` over that directory in CI catches a walkthrough whose code has since
   moved, so explanations are flagged for update instead of silently rotting.

## What not to do

- Do not validate the prose as fact - it is inference. The harness only checks that the citations
  point at real, in-place constructs; the explanation's accuracy is your responsibility, which is
  why step 2 says read the source.
- Do not invent a construct to make a point. If the graph has no such symbol, the claim is wrong.
