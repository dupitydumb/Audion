fn main() {
    // Link libc++ for Android targets — required by native dependencies
    // that compile C++ code (e.g., audio decoders in symphonia/rodio).
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "android" {
        println!("cargo:rustc-link-lib=c++_shared");
    } else if target_os == "ios" {
        println!("cargo:rerun-if-changed=src/integrations/ios_audio.m");
        println!("cargo:rerun-if-changed=src/integrations/ios_folder.m");
        cc::Build::new()
            .file("src/integrations/ios_audio.m")
            .file("src/integrations/ios_folder.m")
            .flag("-fobjc-arc")
            .flag("-miphoneos-version-min=14.0")
            .compile("ios_audio");
        println!("cargo:rustc-link-lib=framework=AVFoundation");
        println!("cargo:rustc-link-lib=framework=MediaPlayer");
        println!("cargo:rustc-link-lib=framework=UIKit");
        println!("cargo:rustc-link-lib=framework=UniformTypeIdentifiers");
    }

    tauri_build::build()
}
