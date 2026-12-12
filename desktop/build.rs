fn main() {
    println!("cargo:rerun-if-changed=assets/cellix.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/cellix.ico")
            .compile()
            .expect("embed the Cellix application icon");
    }
}
