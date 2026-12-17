fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let script = "../harness/cef.py";
        for source in [
            script,
            "src/browser/helper.cc",
            "src/browser/runtime.mm",
            "src/browser/page.mm",
            "src/browser/cursor.h",
            "src/browser/actions.h",
            "src/browser/extensions.h",
        ] {
            println!("cargo:rerun-if-changed={source}");
        }
        let target = std::env::var("TARGET").unwrap();
        let development =
            cfg!(feature = "visual") || std::env::var("PROFILE").as_deref() == Ok("debug");
        let reply = std::process::Command::new("python3")
            .args(["-IB", script, "--prepare", &target])
            .args(development.then_some("--development"))
            .stderr(std::process::Stdio::inherit())
            .output()
            .expect("prepare the pinned CEF package");
        assert!(reply.status.success(), "Chromium preparation failed");
        let folder = std::path::PathBuf::from(std::str::from_utf8(&reply.stdout).unwrap().trim());
        let mut build = cc::Build::new();
        if development {
            println!(
                "cargo:rustc-env=CELLIX_DEV_BUNDLE={}",
                folder.join("dev/Cellix.app").display()
            );
        }
        if cfg!(feature = "visual") {
            build.define("CELLIX_VISUAL", None);
        }
        build
            .cpp(true)
            .flag("-isystem")
            .flag(folder.join("sdk").to_str().unwrap())
            .define("NDEBUG", None)
            .flag("-std=c++20")
            .flag("-fno-exceptions")
            .flag("-fno-rtti")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .flag("-Wno-unused-parameter")
            .flag("-mmacosx-version-min=13.0")
            .file("src/browser/runtime.mm")
            .file("src/browser/page.mm")
            .compile("cellix_chromium");
        println!(
            "cargo:rustc-link-search=native={}",
            folder.join("build/libcef_dll_wrapper").display()
        );
        println!("cargo:rustc-link-lib=static=cef_dll_wrapper");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=QuartzCore");
    }
    println!("cargo:rerun-if-changed=assets/cellix.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/cellix.ico")
            .compile()
            .expect("embed the Cellix application icon");
    }
}
