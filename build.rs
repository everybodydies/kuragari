fn main() {
    // The icon Explorer and the taskbar show for the .exe.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let icon = "assets/logo/app-icon.ico";
        println!("cargo:rerun-if-changed={icon}");
        if let Err(e) = winresource::WindowsResource::new().set_icon(icon).compile() {
            println!("cargo:warning=building without the app icon: {e}");
        }
    }

    // libmpv2-sys links `mpv` but adds no search path. Point at libmpv here:
    //   MPV_LIB_DIR  folder holding mpv.lib (Windows MSVC), libmpv.dll.a
    //                (Windows GNU), libmpv.dylib or libmpv.so
    println!("cargo:rerun-if-env-changed=MPV_LIB_DIR");
    if let Ok(dir) = std::env::var("MPV_LIB_DIR") {
        println!("cargo:rustc-link-search=native={dir}");
    }

    // Homebrew's lib folders aren't on the default linker path on macOS.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        for dir in ["/opt/homebrew/lib", "/usr/local/lib"] {
            if std::path::Path::new(dir).join("libmpv.dylib").exists() {
                println!("cargo:rustc-link-search=native={dir}");
            }
        }
    }
}
