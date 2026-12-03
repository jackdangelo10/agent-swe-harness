//! Installer regression tests for upgrades, customization preservation, and removal.

use super::*;

#[test]
fn install_upgrade_and_uninstall_preserve_customizations() {
    let base = std::env::temp_dir().join(format!("harness-efficiency-install-{}", std::process::id()));
    std::fs::create_dir_all(&base).expect("create fixture");
    write(&base.join(".claude/settings.json"), r#"{"model":"fable","autoCompactWindow":200000}"#).expect("settings");
    install(&base).expect("install");
    let asset = base.join(PLUGIN_DIR).join("hooks/policy.ts");
    let saved = std::fs::read_to_string(&asset).expect("read policy");
    write(&asset, "// User customization\n").expect("customize");
    install(&base).expect("upgrade");
    assert_eq!(std::fs::read_to_string(&asset).unwrap(), "// User customization\n");
    assert_eq!(load_state(&base).unwrap().files["hooks/policy.ts"], saved);
    uninstall(&base).expect("uninstall");
    assert!(asset.exists(), "customized source remains");
    let settings: Value = serde_json::from_str(&std::fs::read_to_string(base.join(".claude/settings.json")).unwrap()).unwrap();
    assert_eq!(settings["model"], "fable");
    assert_eq!(settings["autoCompactWindow"], 200000);
    assert!(settings.get("attribution").is_none(), "installer-owned attribution is removed");
    std::fs::remove_dir_all(base).expect("cleanup");
}

#[test]
fn install_disables_default_attribution_and_uninstall_removes_it() {
    let base = std::env::temp_dir().join(format!(
        "harness-efficiency-attribution-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("create fixture");
    install(&base).expect("install");
    let text = std::fs::read_to_string(base.join(".claude/settings.json")).expect("settings");
    let settings: Value = serde_json::from_str(&text).expect("valid settings");
    assert_eq!(settings["attribution"]["commit"], "");
    assert_eq!(settings["attribution"]["pr"], "");
    assert_eq!(settings["attribution"]["sessionUrl"], false);
    uninstall(&base).expect("uninstall");
    assert!(!base.join(".claude/settings.json").exists());
    std::fs::remove_dir_all(base).expect("cleanup");
}

#[test]
fn install_and_uninstall_preserve_explicit_attribution_choices() {
    let base = std::env::temp_dir().join(format!(
        "harness-efficiency-custom-attribution-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("create fixture");
    write(
        &base.join(".claude/settings.json"),
        r#"{"attribution":{"commit":"Team trailer","sessionUrl":true}}"#,
    )
    .expect("seed settings");
    install(&base).expect("install");
    let text = std::fs::read_to_string(base.join(".claude/settings.json")).expect("settings");
    let settings: Value = serde_json::from_str(&text).expect("valid settings");
    assert_eq!(settings["attribution"]["commit"], "Team trailer");
    assert_eq!(settings["attribution"]["pr"], "");
    assert_eq!(settings["attribution"]["sessionUrl"], true);
    uninstall(&base).expect("uninstall");
    let text = std::fs::read_to_string(base.join(".claude/settings.json")).expect("settings");
    let settings: Value = serde_json::from_str(&text).expect("valid settings");
    assert_eq!(settings["attribution"]["commit"], "Team trailer");
    assert_eq!(settings["attribution"]["sessionUrl"], true);
    assert!(settings["attribution"].get("pr").is_none());
    std::fs::remove_dir_all(base).expect("cleanup");
}

#[test]
fn unchanged_old_asset_updates_and_owned_default_is_removed() {
    let base = std::env::temp_dir().join(format!("harness-efficiency-upgrade-{}", std::process::id()));
    let path = base.join(PLUGIN_DIR).join("hooks/policy.ts");
    write(&path, "old managed content").expect("seed asset");
    let mut state = InstallState::default();
    state.files.insert("hooks/policy.ts".into(), "old managed content".into());
    write(&base.join(INSTALL_STATE), &serde_json::to_string(&state).unwrap()).expect("seed state");
    install(&base).expect("upgrade");
    assert!(std::fs::read_to_string(&path).unwrap().contains("readConfig"));
    let first = std::fs::read_to_string(base.join(INSTALL_STATE)).unwrap();
    install(&base).expect("idempotent install");
    assert_eq!(first, std::fs::read_to_string(base.join(INSTALL_STATE)).unwrap());
    uninstall(&base).expect("uninstall");
    assert!(!base.join(PLUGIN_DIR).exists());
    assert!(!base.join(".claude/settings.json").exists());
    std::fs::remove_dir_all(base).expect("cleanup");
}
