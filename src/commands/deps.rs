//! The deps command: report a package's latest version from its registry.
//!
//! Verifies the current version against the network rather than model memory, satisfying
//! the deps_currency rule before a dependency is added or upgraded. The query goes to the
//! public registry over curl with a generic client name, so no user identity is sent.

use std::process::Command;

use anyhow::{anyhow, Context, Result};

use crate::cli::{DepsArgs, Ecosystem};

/// Look up and print the latest version of a package.
pub fn run(args: &DepsArgs) -> Result<bool> {
    // Resolve the registry URL and fetch the metadata.
    let url = endpoint(args.ecosystem, &args.package);
    let body = fetch(&url)?;
    // Parse the JSON response and pull the version for this ecosystem.
    let value: serde_json::Value =
        serde_json::from_str(&body).context("parsing the registry response as JSON")?;
    let version = extract_version(args.ecosystem, &value)
        .ok_or_else(|| anyhow!("no version found for '{}' (does it exist?)", args.package))?;
    println!(
        "latest {} version of {}: {version}",
        args.ecosystem.label(),
        args.package
    );
    Ok(true)
}

/// The registry metadata URL for a package.
fn endpoint(ecosystem: Ecosystem, package: &str) -> String {
    match ecosystem {
        Ecosystem::Crates => format!("https://crates.io/api/v1/crates/{package}"),
        Ecosystem::Npm => format!("https://registry.npmjs.org/{package}"),
        Ecosystem::Pypi => format!("https://pypi.org/pypi/{package}/json"),
    }
}

/// Pull the latest version string out of the registry's JSON for this ecosystem.
fn extract_version(ecosystem: Ecosystem, value: &serde_json::Value) -> Option<String> {
    let version = match ecosystem {
        // crates.io: prefer the newest stable version, falling back to the newest overall.
        Ecosystem::Crates => value
            .get("crate")
            .and_then(|krate| krate.get("max_stable_version").or_else(|| krate.get("newest_version")))
            .and_then(|v| v.as_str()),
        // npm: the `latest` dist-tag.
        Ecosystem::Npm => value
            .get("dist-tags")
            .and_then(|tags| tags.get("latest"))
            .and_then(|v| v.as_str()),
        // PyPI: the info block's version.
        Ecosystem::Pypi => value
            .get("info")
            .and_then(|info| info.get("version"))
            .and_then(|v| v.as_str()),
    };
    version.map(str::to_string)
}

/// Fetch a URL's body with curl, using a generic client name and a short timeout.
fn fetch(url: &str) -> Result<String> {
    // Run curl with a bounded timeout and a non-identifying user agent.
    let output = Command::new("curl")
        .args(["-sS", "-m", "12", "-A", "swe-harness", url])
        .output()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => anyhow!("curl is required for `deps` but was not found"),
            _ => anyhow!("running curl: {error}"),
        })?;
    // A non-zero exit means a network or lookup failure.
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("curl failed: {}", stderr.trim()));
    }
    let body = String::from_utf8_lossy(&output.stdout).to_string();
    if body.trim().is_empty() {
        return Err(anyhow!("empty response from the registry"));
    }
    Ok(body)
}
