//! Embedded native efficiency plugin assets installed by the harness.

/// Project-relative directory Claude Code discovers as a skills-directory plugin.
pub const PLUGIN_DIR: &str = ".claude/skills/harness-efficiency";
/// Ownership records and runtime output stay in the transient agent workspace.
pub const STATE_DIR: &str = "ai_workspace/efficiency";
/// The installer records exactly which asset contents it owns.
pub const INSTALL_STATE: &str = "ai_workspace/efficiency/install.json";
/// Default context window when the project has not selected its own.
pub const COMPACT_WINDOW: u64 = 150_000;
/// Source templates, embedded so installation requires no checkout or network.
pub const ASSETS: &[(&str, &str)] = &[
    (".claude-plugin/plugin.json", include_str!("../../../adapters/claude-code/efficiency/.claude-plugin/plugin.json")),
    ("hooks/hooks.json", include_str!("../../../adapters/claude-code/efficiency/hooks/hooks.json")),
    ("hooks/register.ts", include_str!("../../../adapters/claude-code/efficiency/hooks/register.ts")),
    ("hooks/policy.ts", include_str!("../../../adapters/claude-code/efficiency/hooks/policy.ts")),
    ("hooks/lifecycle.ts", include_str!("../../../adapters/claude-code/efficiency/hooks/lifecycle.ts")),
    ("hooks/records.ts", include_str!("../../../adapters/claude-code/efficiency/hooks/records.ts")),
    ("agents/harness-reader.md", include_str!("../../../adapters/claude-code/efficiency/agents/harness-reader.md")),
    ("agents/harness-reasoner.md", include_str!("../../../adapters/claude-code/efficiency/agents/harness-reasoner.md")),
    ("agents/harness-fable.md", include_str!("../../../adapters/claude-code/efficiency/agents/harness-fable.md")),
];
