fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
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
