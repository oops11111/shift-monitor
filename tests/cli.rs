//! Process-level checks keep configuration commands isolated from the user's settings.

use std::path::Path;
use std::process::{Command, Output};

fn run(config: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_shift-monitor"))
        .env("SHIFT_MONITOR_CONFIG", config)
        .args(args)
        .output()
        .expect("run shift-monitor")
}

fn success(output: &Output) {
    assert!(
        output.status.success(),
        "stdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn help_version_and_argument_errors_do_not_touch_configuration() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.json");
    let help = run(&config, &["--help"]);
    success(&help);
    assert!(String::from_utf8_lossy(&help.stdout).contains("--list"));
    let version = run(&config, &["--version"]);
    success(&version);
    assert!(String::from_utf8_lossy(&version.stdout).contains(env!("CARGO_PKG_VERSION")));
    let bad = run(&config, &["--display", "1", "--input", "invalid"]);
    assert_eq!(bad.status.code(), Some(3));
    assert!(!config.exists());
}

#[test]
fn config_round_trip_and_rejected_import_preserve_saved_settings() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("nested").join("config.json");
    let source = dir.path().join("source.json");
    let exported = dir.path().join("exported.json");
    std::fs::write(
        &source,
        r#"{
            "schema":1,
            "notifications":false,
            "aliases":[{"display":"DEL-1234-5678","input":"hdmi1","name":"Work laptop"}],
            "hotkeys":[{"shortcut":"Control+Alt+KeyM","display":"DEL-1234-5678","toggle":["hdmi1","dp1"]}]
        }"#,
    )
    .unwrap();
    success(&run(
        &config,
        &["--config-import", source.to_str().unwrap()],
    ));
    let saved = std::fs::read(&config).unwrap();
    success(&run(
        &config,
        &["--config-export", exported.to_str().unwrap()],
    ));
    let imported: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    let exported: serde_json::Value =
        serde_json::from_slice(&std::fs::read(exported).unwrap()).unwrap();
    assert_eq!(imported, exported);

    for invalid in [
        r#"{"schema":99}"#,
        r#"{"schema":1,"unknown":true}"#,
        r#"{"schema":1,"aliases":[{"display":"1","input":"hdmi1","name":"Bad"}]}"#,
        "{invalid json",
    ] {
        std::fs::write(&source, invalid).unwrap();
        let rejected = run(&config, &["--config-import", source.to_str().unwrap()]);
        assert!(!rejected.status.success());
        assert_eq!(std::fs::read(&config).unwrap(), saved);
    }
}

#[test]
fn missing_configuration_exports_defaults_without_creating_user_config() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("missing.json");
    let exported = dir.path().join("defaults.json");
    let path = run(&config, &["--config-path"]);
    success(&path);
    assert_eq!(
        String::from_utf8(path.stdout).unwrap().trim(),
        config.to_str().unwrap()
    );
    success(&run(
        &config,
        &["--config-export", exported.to_str().unwrap()],
    ));
    assert!(!config.exists());
    let defaults: serde_json::Value =
        serde_json::from_slice(&std::fs::read(exported).unwrap()).unwrap();
    assert_eq!(defaults["schema"], 1);
    assert_eq!(defaults["verify_input"], true);
    assert_eq!(defaults["aliases"], serde_json::json!([]));
    assert_eq!(defaults["hotkeys"], serde_json::json!([]));
}

#[test]
fn invalid_autostart_actions_are_argument_errors_without_side_effects() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("settings").join("config.json");
    for args in [
        vec!["--autostart", "invalid"],
        vec!["--autostart"],
        vec!["--autostart", "enable", "extra"],
    ] {
        let output = run(&config, &args);
        assert_eq!(output.status.code(), Some(3));
        assert!(String::from_utf8_lossy(&output.stderr).contains("--autostart"));
        assert!(!config.parent().unwrap().exists());
    }
}

#[test]
fn raw_and_verification_settings_are_validated_without_hardware() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("settings.json");
    let source = dir.path().join("import.json");
    std::fs::write(&source,r#"{"schema":1,"verify_input":false,"aliases":[{"display":"TEST","input":"0x010F","name":"Wide"},{"display":"TEST","input":"dp1","name":"DP"}]}"#).unwrap();
    success(&run(
        &config,
        &["--config-import", source.to_str().unwrap()],
    ));
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&config).unwrap()).unwrap();
    assert_eq!(saved["verify_input"], false);
    assert_eq!(saved["aliases"][0]["input"], "0x010F");
    for args in [
        vec!["--no-verify", "--get", "--display", "missing"],
        vec!["--no-verify", "--list"],
        vec!["--raw", "--list"],
        vec!["--display", "missing", "--input", "0x10000"],
    ] {
        assert_eq!(run(&config, &args).status.code(), Some(3));
    }
}
