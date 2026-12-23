//! What a launch of the real program does before its window, in homes of the test's own.

/// 0.39.0 died at every launch: the migration asked WebKit for its named stores before WebKit
/// had started. The migration itself is left out of test builds, so only the program shows it.
#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the WebKit profiles belong to macOS"
)]
fn the_first_launch_can_ask_webkit_for_its_old_profiles() {
    #[cfg(target_os = "macos")]
    {
        let home = tempfile::tempdir().unwrap();
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_cellix-desktop"))
            .arg("--check-webkit")
            .env("HOME", home.path())
            .env("CFFIXED_USER_HOME", home.path())
            .env("TMPDIR", home.path())
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("WebKit answered"));
    }
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../crates/test_env.rs"]
mod test_env;
