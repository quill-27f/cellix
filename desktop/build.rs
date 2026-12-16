fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let script = "../harness/cef.py";
        for source in [script, "src/browser/helper.cc", "src/browser/runtime.mm"] {
            println!("cargo:rerun-if-changed={source}");
        }
        let target = std::env::var("TARGET").unwrap();
        let reply = std::process::Command::new("python3")
            .args(["-IB", script, "--prepare", &target])
            .stderr(std::process::Stdio::inherit())
            .output()
            .expect("prepare the pinned CEF package");
        assert!(reply.status.success(), "Chromium preparation failed");
        let folder = std::path::PathBuf::from(std::str::from_utf8(&reply.stdout).unwrap().trim());
        cc::Build::new()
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
            .compile("cellix_chromium");
        println!(
            "cargo:rustc-link-search=native={}",
            folder.join("build/libcef_dll_wrapper").display()
        );
        println!("cargo:rustc-link-lib=static=cef_dll_wrapper");
        println!("cargo:rerun-if-changed=src/browser/web.m");
        let mut build = cc::Build::new();
        if cfg!(feature = "visual") {
            build.define("CELLIX_VISUAL", None);
        }
        build
            .file("src/browser/web.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("cellix_page");
        println!("cargo:rustc-link-lib=framework=WebKit");
        println!("cargo:rustc-link-lib=framework=AppKit");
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
