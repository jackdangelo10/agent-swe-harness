//! Loading and interpretation of `harness.config.toml`.
//!
//! Exposes the per-project settings the checks need. The config may contain
//! more than this module models (for example the per-language typing tables);
//! serde ignores unknown keys, so the full file still parses.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::rules::Tier;

/// Per-project configuration: active languages, workspace settings, and rule overrides.
#[derive(Debug, Default, Deserialize)]
pub struct HarnessConfig {
    /// Languages active in this repository.
    #[serde(default)]
    #[allow(dead_code)] // deserialized contract; consumed by language filtering in a later phase
    pub languages: Vec<String>,
    /// Where transient agent output must live.
    #[serde(default)]
    pub workspace: WorkspaceConfig,
    /// Optional glossary location.
    #[serde(default)]
    #[allow(dead_code)] // deserialized contract; consumed by the scorecard
    pub glossary: Option<GlossaryConfig>,
    /// Per-rule overrides, keyed by rule id.
    #[serde(default)]
    pub rules: BTreeMap<String, RuleSettings>,
    /// The ratchet baseline of grandfathered rule hits.
    #[serde(default)]
    pub baseline: BaselineConfig,
    /// Which files count as code (include/exclude globs).
    #[serde(default)]
    pub files: FilesConfig,
    /// Extra project content compiled into the generated agent docs.
    #[serde(default)]
    pub docs: DocsConfig,
    /// The PreToolUse command guard rules.
    #[serde(default)]
    pub guard: GuardConfig,
    /// Project-defined checks (banned patterns, path-scoped rules).
    #[serde(default)]
    pub check: ProjectChecks,
    /// Secret-hygiene policy: patterns that must be gitignored and never tracked.
    #[serde(default)]
    pub secrets: SecretsConfig,
    /// The directory the config was found in; relative paths (like the baseline) resolve here.
    /// Set during `load` to the git worktree root when the config is anchored there; empty = cwd.
    #[serde(skip)]
    pub base_dir: PathBuf,
}

/// Project-defined checks a repo expresses in config, without changing harness code.
#[derive(Debug, Default, Deserialize)]
pub struct ProjectChecks {
    /// Banned-pattern rules, from `[[check.ban]]`.
    #[serde(default)]
    pub ban: Vec<BanRule>,
    /// Path-scoped pattern rules, from `[[check.path_rule]]`.
    #[serde(default)]
    pub path_rule: Vec<PathRule>,
    /// Folder-structure rules, from `[[check.structure]]`.
    #[serde(default)]
    pub structure: Vec<StructureRule>,
    /// Escape-hatch project check scripts, from `[[check.script]]`.
    #[serde(default)]
    pub script: Vec<ScriptRule>,
}

/// Secret-hygiene policy: patterns that must be covered by .gitignore and never git-tracked.
#[derive(Debug, Deserialize)]
pub struct SecretsConfig {
    /// The tier of a hygiene violation: block (default), flag, or off.
    #[serde(default = "default_secrets_tier")]
    pub tier: Tier,
    /// Sensitive filename patterns (globs) that must be gitignored and must not be tracked.
    #[serde(default = "default_secret_patterns")]
    pub patterns: Vec<String>,
    /// Patterns exempt from the tracked-file check (for example committed .env.example files).
    #[serde(default = "default_secret_allow")]
    pub allow: Vec<String>,
}

impl Default for SecretsConfig {
    /// The default policy: block, with the common secret patterns and example-file exemptions.
    fn default() -> Self {
        Self { tier: default_secrets_tier(), patterns: default_secret_patterns(), allow: default_secret_allow() }
    }
}

/// The default tier for secret-hygiene violations: block.
fn default_secrets_tier() -> Tier {
    Tier::Block
}

/// The default sensitive patterns: the .env family, common private keys, and credential files.
fn default_secret_patterns() -> Vec<String> {
    [
        ".env", ".env.*", "*.pem", "*.key", "*.p12", "*.pfx", "*.p8", "*.keystore", "*.jks",
        "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", "credentials.json", "*.pkcs12",
    ]
    .iter()
    .map(|pattern| pattern.to_string())
    .collect()
}

/// The default tracked-check exemptions: example and template env files.
fn default_secret_allow() -> Vec<String> {
    [".env.example", ".env.sample", ".env.template", ".env.dist"].iter().map(|pattern| pattern.to_string()).collect()
}

/// A folder-structure rule: directories matching a glob must contain certain files.
#[derive(Debug, Deserialize)]
pub struct StructureRule {
    /// A stable id for this rule.
    #[serde(default)]
    pub id: Option<String>,
    /// A glob matching the directories the rule applies to.
    pub dir: String,
    /// Globs each matching directory must contain at least one child file for.
    #[serde(default)]
    pub requires: Vec<String>,
    /// Required heading substrings per file: each named file must contain each heading.
    #[serde(default)]
    pub headings: BTreeMap<String, Vec<String>>,
    /// The reason shown when a required file is missing.
    #[serde(default)]
    pub reason: String,
    /// The tier of a violation: block or flag.
    #[serde(default = "default_project_tier")]
    pub tier: Tier,
}

/// An escape-hatch project check: a command whose `path:line: message` output becomes findings.
#[derive(Debug, Deserialize)]
pub struct ScriptRule {
    /// A stable id for this script's findings.
    #[serde(default)]
    pub id: Option<String>,
    /// The command to run (split on whitespace; executed directly, not via a shell).
    pub run: String,
    /// The tier of the findings the script reports.
    #[serde(default = "default_project_tier")]
    pub tier: Tier,
}

/// A banned pattern: flag a regex in the files it applies to, minus the exempt ones.
#[derive(Debug, Deserialize)]
pub struct BanRule {
    /// A stable id for this rule, so a baseline or `harness:allow` can target it.
    #[serde(default)]
    pub id: Option<String>,
    /// The regular expression that is not allowed.
    pub pattern: String,
    /// The reason shown when the pattern is found.
    #[serde(default)]
    pub reason: String,
    /// File globs the rule applies to; empty means every code file. (`in` in the TOML.)
    #[serde(default, rename = "in")]
    pub within: Vec<String>,
    /// File globs exempt from the rule (checked after `in`).
    #[serde(default)]
    pub not_in: Vec<String>,
    /// Which part of a line the pattern is matched against. (`where` in the TOML.)
    #[serde(default, rename = "where")]
    pub scope: WhereScope,
    /// The tier of a match: block or flag.
    #[serde(default = "default_project_tier")]
    pub tier: Tier,
}

/// Which part of a line a banned pattern is matched against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WhereScope {
    /// The whole line (the default).
    #[default]
    Line,
    /// Only the comment portion of the line.
    Comment,
    /// Only the non-comment (code) portion of the line.
    Code,
    /// Only the contents of quoted string literals on the line.
    String,
}

/// A path-scoped rule: a pattern allowed only inside, or forbidden inside, given folders.
#[derive(Debug, Deserialize)]
pub struct PathRule {
    /// A stable id for this rule, so a baseline or `harness:allow` can target it.
    #[serde(default)]
    pub id: Option<String>,
    /// The regular expression this rule is about.
    pub pattern: String,
    /// The reason shown when the rule is violated.
    #[serde(default)]
    pub reason: String,
    /// The pattern may appear only in these path globs; a match elsewhere is flagged.
    #[serde(default)]
    pub only_in: Vec<String>,
    /// The pattern must not appear in these path globs; a match inside is flagged.
    #[serde(default)]
    pub forbidden_in: Vec<String>,
    /// The tier of a violation: block or flag.
    #[serde(default = "default_project_tier")]
    pub tier: Tier,
}

/// The default tier for a project-defined check: flag.
fn default_project_tier() -> Tier {
    Tier::Flag
}

/// The command guard: deny/ask rules evaluated before a shell command runs.
#[derive(Debug, Default, Deserialize)]
pub struct GuardConfig {
    /// The guard rules, from the `[[guard.rule]]` array-of-tables, in priority order.
    #[serde(default)]
    pub rule: Vec<GuardRule>,
}

/// One command-guard rule: a command pattern plus what to do and when.
#[derive(Debug, Deserialize)]
pub struct GuardRule {
    /// Deny the command outright, or ask the user to confirm it.
    pub action: GuardAction,
    /// A regular expression matched against the shell command text.
    #[serde(rename = "match")]
    pub pattern: String,
    /// The reason shown to the agent (and the user) when the rule fires.
    #[serde(default)]
    pub reason: String,
    /// Skip the rule when every listed environment variable holds the given value.
    #[serde(default)]
    pub unless_env: BTreeMap<String, String>,
    /// Fire only when a file staged for commit matches one of these globs.
    #[serde(default)]
    pub staged: Vec<String>,
    /// Fire when the command's commit message (`-m`) does not match this regex.
    #[serde(default)]
    pub commit_msg_requires: Option<String>,
}

/// What a guard rule does when it fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GuardAction {
    /// Block the command.
    Deny,
    /// Ask the user to confirm the command.
    Ask,
}

/// File-selection settings: which walked files count as code for the checks.
#[derive(Debug, Default, Deserialize)]
pub struct FilesConfig {
    /// Glob patterns to include; empty means every walked file is eligible.
    #[serde(default)]
    pub include: Vec<String>,
    /// Glob patterns to exclude, applied after include (for generated files, vendored code).
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// Settings for the generated agent docs: extra project content to compile in.
#[derive(Debug, Default, Deserialize)]
pub struct DocsConfig {
    /// Markdown files appended verbatim to `CLAUDE.md` and `AGENTS.md`, so the generated file
    /// can carry project facts and custom sections and fully replace a hand-written one.
    #[serde(default)]
    pub append: Vec<String>,
}

/// Baseline settings: where the grandfathered-hit counts live.
#[derive(Debug, Deserialize)]
pub struct BaselineConfig {
    /// The baseline file path, relative to the repo root.
    #[serde(default = "default_baseline_path")]
    pub path: String,
}

impl Default for BaselineConfig {
    /// The default baseline location, `.harness/baseline`.
    fn default() -> Self {
        Self { path: default_baseline_path() }
    }
}

/// The default baseline file path.
fn default_baseline_path() -> String {
    ".harness/baseline".to_string()
}

/// Workspace settings: the directory for transient output and whether it is enforced.
#[derive(Debug, Deserialize)]
pub struct WorkspaceConfig {
    /// The workspace directory name.
    #[serde(default = "default_workspace_dir")]
    pub dir: String,
    /// When true, transient files are allowed outside the workspace.
    #[serde(default)]
    pub allow_transient_outside: bool,
    /// Override for the briefs directory; `""` disables the brief ambiguity gate.
    #[serde(default)]
    pub briefs: Option<String>,
    /// Override for the concept registry file; `""` disables the registry.
    #[serde(default)]
    pub registry: Option<String>,
    /// Optional command that generates the registry TOML on stdout, instead of a hand-written file.
    #[serde(default)]
    pub registry_command: Option<String>,
}

impl Default for WorkspaceConfig {
    /// The default workspace: `ai_workspace`, enforced, with the standard sub-paths.
    fn default() -> Self {
        Self {
            dir: default_workspace_dir(),
            allow_transient_outside: false,
            briefs: None,
            registry: None,
            registry_command: None,
        }
    }
}

impl WorkspaceConfig {
    /// The briefs directory, or `None` when the brief ambiguity gate is disabled.
    pub fn briefs_dir(&self) -> Option<String> {
        resolve_path(&self.briefs, || format!("{}/briefs", self.dir))
    }

    /// The concept registry path, or `None` when the registry is disabled.
    pub fn registry_path(&self) -> Option<String> {
        resolve_path(&self.registry, || format!("{}/registry/concepts.toml", self.dir))
    }
}

/// Resolve an optional path: unset uses the default, `""` disables, else the given value.
fn resolve_path(configured: &Option<String>, default: impl Fn() -> String) -> Option<String> {
    match configured {
        None => Some(default()),
        Some(value) if value.trim().is_empty() => None,
        Some(value) => Some(value.clone()),
    }
}

/// The default workspace directory name.
fn default_workspace_dir() -> String {
    "ai_workspace".to_string()
}

/// Glossary settings: where human-facing knowledge entries live.
#[derive(Debug, Deserialize)]
pub struct GlossaryConfig {
    /// The glossary directory.
    #[allow(dead_code)] // deserialized contract; consumed by the scorecard
    pub dir: String,
}

/// A single rule's per-project override: an optional tier and optional thresholds.
///
/// Unknown keys (such as the per-language tables under `[rules.typing]`) are ignored,
/// so an entry that is not a flat rule simply yields the defaults here.
#[derive(Debug, Default, Deserialize)]
pub struct RuleSettings {
    /// Overridden tier, if any.
    #[serde(default)]
    pub tier: Option<Tier>,
    /// Overridden line limit for `file_length`.
    #[serde(default)]
    pub max_lines: Option<usize>,
    /// Overridden sibling-file limit for `dir_file_count`.
    #[serde(default)]
    pub max_files: Option<usize>,
    /// Overridden token threshold for `duplication`.
    #[serde(default)]
    pub min_tokens: Option<usize>,
}

impl HarnessConfig {
    /// Load the config from `path`. A missing file yields the defaults.
    ///
    /// A cwd-relative path that is not present is retried at the git worktree root, so running
    /// from a subdirectory or a linked worktree finds and anchors to that tree's own config and
    /// baseline. The directory the config is found in is recorded as `base_dir`.
    pub fn load(path: &Path) -> Result<Self> {
        let (effective, base_dir) = resolve_config_path(path);
        // Treat a missing config as "all defaults" rather than an error.
        if !effective.exists() {
            return Ok(Self { base_dir, ..Self::default() });
        }
        // Read and parse the TOML into the typed config.
        let text = std::fs::read_to_string(&effective)
            .with_context(|| format!("reading config {}", effective.display()))?;
        let mut config: Self =
            toml::from_str(&text).with_context(|| format!("parsing config {}", effective.display()))?;
        config.base_dir = base_dir;
        Ok(config)
    }

    /// The configured override for a rule id, if the config names it.
    pub fn rule(&self, id: &str) -> Option<&RuleSettings> {
        self.rules.get(id)
    }

    /// The baseline file path, resolved against the config's `base_dir` (the worktree root).
    pub fn baseline_path(&self) -> PathBuf {
        self.base_dir.join(&self.baseline.path)
    }
}

/// Resolve a config path to the file to read and the directory to anchor relative paths against.
///
/// An existing or absolute path is used as given. A missing cwd-relative path is retried at the
/// git worktree root, so a worktree's own config and baseline win over the cwd's.
fn resolve_config_path(path: &Path) -> (PathBuf, PathBuf) {
    // An absolute or already-present path is used as given, anchored at its own directory.
    if path.is_absolute() || path.exists() {
        let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
        return (path.to_path_buf(), base);
    }
    // A missing relative path is retried at the git worktree root, anchored there when found.
    if let Some(root) = repo_root() {
        let anchored = root.join(path);
        if anchored.exists() {
            return (anchored, root);
        }
    }
    // Fall back to the path as given (cwd-relative), anchored at the cwd (empty base).
    (path.to_path_buf(), PathBuf::new())
}

/// The git worktree root (`git rev-parse --show-toplevel`), or `None` when git is unavailable.
fn repo_root() -> Option<PathBuf> {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let root = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if root.is_empty() {
        None
    } else {
        Some(PathBuf::from(root))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Optional workspace paths resolve: unset -> default, "" -> disabled, value -> value.
    #[test]
    fn workspace_paths_resolve_and_disable() {
        let default = WorkspaceConfig::default();
        assert_eq!(default.briefs_dir().as_deref(), Some("ai_workspace/briefs"));
        assert_eq!(default.registry_path().as_deref(), Some("ai_workspace/registry/concepts.toml"));
        // An empty (or whitespace) override disables the path.
        let disabled = WorkspaceConfig {
            briefs: Some(String::new()),
            registry: Some("  ".to_string()),
            ..WorkspaceConfig::default()
        };
        assert!(disabled.briefs_dir().is_none());
        assert!(disabled.registry_path().is_none());
        // A concrete override is used as given, for both paths.
        let custom = WorkspaceConfig {
            briefs: Some("plans".to_string()),
            registry: Some("index.toml".to_string()),
            ..WorkspaceConfig::default()
        };
        assert_eq!(custom.briefs_dir().as_deref(), Some("plans"));
        assert_eq!(custom.registry_path().as_deref(), Some("index.toml"));
    }

    /// The baseline path anchors at `base_dir` (the worktree root), but an absolute path wins.
    #[test]
    fn baseline_path_anchors_at_base_dir() {
        let mut config = HarnessConfig { base_dir: PathBuf::from("/repo/root"), ..Default::default() };
        config.baseline.path = ".harness/baseline".to_string();
        assert_eq!(config.baseline_path(), PathBuf::from("/repo/root/.harness/baseline"));
        // An empty base dir keeps the path cwd-relative, as before worktree anchoring.
        config.base_dir = PathBuf::new();
        assert_eq!(config.baseline_path(), PathBuf::from(".harness/baseline"));
        // An absolute baseline path ignores the base dir entirely.
        config.base_dir = PathBuf::from("/repo/root");
        config.baseline.path = "/abs/baseline".to_string();
        assert_eq!(config.baseline_path(), PathBuf::from("/abs/baseline"));
    }
}
