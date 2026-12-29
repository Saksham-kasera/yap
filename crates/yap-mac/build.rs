fn main() {
    println!("cargo:rerun-if-changed=macos/yap_mac_bridge.m");

    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        compile_macos_bridge();
    }
}

#[cfg(target_os = "macos")]
fn compile_macos_bridge() {
    cc::Build::new()
        .file("macos/yap_mac_bridge.m")
        .flag("-fobjc-arc")
        .flag("-O2")
        .warnings(true)
        .compile("yap_mac_bridge");

    for framework in [
        "Cocoa",
        "AppKit",
        "Foundation",
        "CoreGraphics",
        "CoreText",
        "ApplicationServices",
        "AVFoundation",
        "Carbon",
        "Security",
        "QuartzCore",
        "IOKit",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
