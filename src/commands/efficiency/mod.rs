//! Install the native efficiency policy and Claude attribution defaults without clobbering customizations.

mod assets;
mod compatibility;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use assets::{ASSETS, COMPACT_WINDOW, INSTALL_STATE, PLUGIN_DIR, STATE_DIR};

/// Last installed contents, used to distinguish owned assets from user changes.
#[derive(Default, Deserialize, Serialize)]
struct InstallState {
    /// Plugin-relative filenames and the exact last installed text.
    files: BTreeMap<String, String>,
    /// Top-level settings added by this installer; pre-existing keys are never owned.
    settings: BTreeMap<String, Value>,
}

/// Install current templates, context defaults, and missing attribution fields without overriding user choices.
pub fn install(base: &Path) -> Result<()> {
    let mut state = load_state(base)?;
    // Update only absent assets or assets that still equal the previous managed version.
    for (relative, content) in ASSETS {
        let path = base.join(PLUGIN_DIR).join(relative);
        let existing = read_optional(&path)?;
        if existing.as_deref() == Some(content) {
            state.files.insert((*relative).to_string(), (*content).to_string());
        } else if existing.is_none() || existing.as_ref() == state.files.get(*relative) {
            write(&path, content)?;
            state.files.insert((*relative).to_string(), (*content).to_string());
            println!("  update {PLUGIN_DIR}/{relative}");
        } else {
            println!("  keep   {PLUGIN_DIR}/{relative} (customized; efficiency upgrade not fully applied)");
        }
    }
    // Keep explicit project choices; the runtime owns model selection, not the user's picker.
    let path = base.join(".claude/settings.json");
    let mut settings: Value = serde_json::from_str(&read_optional(&path)?.unwrap_or_else(|| "{}".into()))
        .context("parsing Claude settings for efficiency defaults")?;
    let object = settings.as_object_mut().context("Claude settings must be an object")?;
    if !object.contains_key("autoCompactWindow") {
        let value = json!(COMPACT_WINDOW);
        object.insert("autoCompactWindow".into(), value.clone());
        state.settings.insert("autoCompactWindow".into(), value);
    }
    install_missing_attribution(object, &mut state.settings);
    write(&path, &format!("{}\n", serde_json::to_string_pretty(&settings)?))?;
    write(&base.join(INSTALL_STATE), &serde_json::to_string_pretty(&state)?)?;
    compatibility::report(base);
    Ok(())
}

/// Remove unchanged managed assets and settings; keep handoffs, user settings, and customizations.
pub fn uninstall(base: &Path) -> Result<()> {
    let state = load_state(base)?;
    for (relative, content) in &state.files {
        // Only the embedded allowlist is eligible, even if an ownership record was edited.
        if !ASSETS.iter().any(|(allowed, _)| allowed == relative) {
            bail!("unexpected efficiency asset in install record: {relative}");
        }
        let path = base.join(PLUGIN_DIR).join(relative);
        if read_optional(&path)?.as_ref() == Some(content) {
            std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
        }
    }
    let path = base.join(".claude/settings.json");
    if let Some(text) = read_optional(&path)? {
        let mut settings: Value = serde_json::from_str(&text)?;
        let object = settings.as_object_mut().context("Claude settings must be an object")?;
        remove_owned_settings(object, state.settings);
        if object.is_empty() {
            std::fs::remove_file(&path)?;
        } else {
            write(&path, &format!("{}\n", serde_json::to_string_pretty(&settings)?))?;
        }
    }
    // Prune only empty directories; telemetry and user handoffs are retained.
    for relative in ["hooks", "agents", ".claude-plugin", ""] {
        remove_empty(&base.join(PLUGIN_DIR).join(relative))?;
    }
    if base.join(INSTALL_STATE).exists() {
        std::fs::remove_file(base.join(INSTALL_STATE))?;
    }
    remove_empty(&base.join(STATE_DIR))?;
    Ok(())
}

/// Add only absent Claude attribution fields and record each value for safe uninstall.
fn install_missing_attribution(
    settings: &mut serde_json::Map<String, Value>,
    owned: &mut BTreeMap<String, Value>,
) {
    let attribution = settings.entry("attribution").or_insert_with(|| json!({}));
    let Some(attribution) = attribution.as_object_mut() else {
        return;
    };
    for (field, value) in [
        ("commit", json!("")),
        ("pr", json!("")),
        ("sessionUrl", json!(false)),
    ] {
        if !attribution.contains_key(field) {
            attribution.insert(field.into(), value.clone());
            owned.insert(format!("attribution.{field}"), value);
        }
    }
}

/// Remove unchanged installer-owned settings while preserving project edits.
fn remove_owned_settings(
    settings: &mut serde_json::Map<String, Value>,
    owned: BTreeMap<String, Value>,
) {
    for (key, value) in owned {
        if key == "autoCompactWindow" && settings.get(&key) == Some(&value) {
            settings.remove(&key);
        } else if let Some(field) = key.strip_prefix("attribution.") {
            let remove_attribution = if let Some(Value::Object(attribution)) = settings.get_mut("attribution") {
                if attribution.get(field) == Some(&value) {
                    attribution.remove(field);
                }
                attribution.is_empty()
            } else {
                false
            };
            if remove_attribution {
                settings.remove("attribution");
            }
        }
    }
}

/// Read ownership state; malformed state must never authorize overwriting files.
fn load_state(base: &Path) -> Result<InstallState> {
    match read_optional(&base.join(INSTALL_STATE))? {
        Some(text) => serde_json::from_str(&text).context("reading efficiency ownership record"),
        None => Ok(InstallState::default()),
    }
}

/// Read a regular file if present; propagate all failures except absence.
fn read_optional(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

/// Write an installer asset after ensuring its parent directory exists.
fn write(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}

/// Prune an empty directory, retaining absent or nonempty directories deliberately.
fn remove_empty(path: &Path) -> Result<()> {
    match std::fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::DirectoryNotEmpty) => Ok(()),
        Err(error) => Err(error).with_context(|| format!("pruning {}", path.display())),
    }
}
