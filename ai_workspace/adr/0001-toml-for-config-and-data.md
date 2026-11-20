# ADR-0001: TOML for all harness config and data files

Date: 2026-11-20
Status: accepted

## Context

The harness needs a format for its configuration (`harness.config.toml`), its canonical
rule set (`rules/rules.toml`), and its structured data (the concept registry). The design
draft originally sketched these in YAML. A single format should be chosen and used
consistently — "pick one and stay consistent" is itself a harness principle, so the choice
sets a precedent the whole repo follows.

## Options considered

- **TOML** — unambiguous, minimal surface, no significant-whitespace footguns, strong in
  the Rust and Godot ecosystems this harness targets. Arrays-of-tables express the rule
  set and registry cleanly. Less graceful for deeply nested data.
- **YAML** — nicer for deep nesting, but whitespace-sensitive and full of sharp edges
  (implicit typing, the Norway problem) that cause exactly the silent drift the harness
  exists to prevent.
- **JSON** — universal but comment-hostile, and comments are load-bearing in these files.

## Decision

Use TOML for all harness configuration and structured data files.

## Consequences

Config, rules, and registry stay legible and comment-rich with no whitespace traps. The
rule set and registry are modeled as arrays-of-tables. Deep nesting is kept shallow by
design, which also pushes the files toward the flatter, feature-oriented shape the harness
favors. Any future harness data file follows this precedent unless an ADR supersedes it.
