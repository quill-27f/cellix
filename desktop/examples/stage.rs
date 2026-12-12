//! Stage native desktop and CLI artifacts together, without signing or publishing.
use std::{env, fs, io, path::Path, process::Command};

fn stage(desktop: &Path, cli: &Path, out: &Path) -> io::Result<()> {
    if !desktop.is_file() || !cli.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Both the desktop and CLI executables are required",
        ));
    }
    fs::create_dir(out)?;
    let dir = if cfg!(target_os = "macos") {
        let contents = out.join("Cellix.app/Contents");
        fs::create_dir_all(contents.join("MacOS"))?;
        fs::create_dir_all(contents.join("Resources"))?;
        fs::write(
            contents.join("Resources/Cellix.icns"),
            include_bytes!("../assets/Cellix.icns"),
        )?;
        fs::write(
            contents.join("Info.plist"),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>cellix-desktop</string>
<key>CFBundleIdentifier</key><string>dev.cellix.desktop</string>
<key>CFBundleIconFile</key><string>Cellix.icns</string>
<key>CFBundleName</key><string>Cellix</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>{0}</string>
<key>CFBundleVersion</key><string>{0}</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>"#,
                env!("CARGO_PKG_VERSION")
            ),
        )?;
        contents.join("MacOS")
    } else {
        out.to_owned()
    };
    let binary = dir.join(format!("cellix-desktop{}", env::consts::EXE_SUFFIX));
    fs::copy(desktop, &binary)?;
    fs::copy(cli, dir.join(format!("cellix{}", env::consts::EXE_SUFFIX)))?;
    if !Command::new(binary).arg("--version").status()?.success() {
        return Err(io::Error::other("Desktop version check failed"));
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [desktop, cli, out] = args.as_slice() else {
        return Err(io::Error::other(
            "Usage: stage DESKTOP_BINARY CLI_BINARY NEW_DIRECTORY",
        ));
    };
    stage(desktop.as_ref(), cli.as_ref(), out.as_ref())
}

#[test]
fn rejects_missing_inputs_and_existing_destinations() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("missing");
    assert!(stage(&missing, &missing, tmp.path()).is_err());
    let file = env::current_exe().unwrap();
    assert_eq!(
        stage(&file, &file, tmp.path()).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
}
