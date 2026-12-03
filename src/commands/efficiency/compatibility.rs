//! Report installed-client compatibility without mistaking validation for runtime activation.

use std::path::Path;
use std::process::Command;

use super::assets::PLUGIN_DIR;

/// Minimum version validated against the native runtime API.
const MINIMUM_VERSION: (u32, u32, u32) = (2, 1, 334);

/// Report local validation; the in-session status command alone confirms activation.
pub fn report(base: &Path) {
    let output = match Command::new("claude").arg("--version").output() {
        Ok(output) if output.status.success() => output,
        Ok(_) => {
            println!("  efficiency installed, NOT validated: claude --version failed");
            return;
        }
        Err(error) => {
            println!("  efficiency installed, NOT active here: Claude Code unavailable ({error})");
            return;
        }
    };
    let version = String::from_utf8_lossy(&output.stdout);
    if !supported(&version) {
        println!("  efficiency installed, NOT compatible: requires Claude Code 2.1.334+, found {}", version.trim());
        return;
    }
    match Command::new("claude").args(["plugin", "validate", "--strict"]).arg(base.join(PLUGIN_DIR)).output() {
        Ok(output) if output.status.success() => println!("  efficiency installed and validated (runtime activation not yet confirmed)"),
        Ok(output) => println!("  efficiency installed, validation FAILED: {}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)),
        Err(error) => println!("  efficiency installed, validation unavailable: {error}"),
    }
    println!("  launch Claude from this repo root and trust it; /reload-plugins in an open session");
    println!("  run /harness-status to confirm ACTIVE routing; managed policy or disabled plugins can prevent loading");
}

/// Compare a CLI version prefix numerically, rejecting unknown version formats.
fn supported(text: &str) -> bool {
    let parts: Vec<u32> = text.split_whitespace().next().unwrap_or("").split('.').map(str::parse).collect::<Result<_, _>>().unwrap_or_default();
    matches!(parts.as_slice(), [major, minor, patch] if (*major, *minor, *patch) >= MINIMUM_VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_gate_is_numeric() {
        assert!(supported("2.1.334 (Claude Code)"));
        assert!(supported("2.2.0"));
        assert!(!supported("2.1.99"));
        assert!(!supported("unknown"));
    }
}
