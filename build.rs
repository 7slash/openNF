use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo::rerun-if-changed=src/platform/macos.m");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    for key in ["MACOSX_DEPLOYMENT_TARGET", "SDKROOT", "DEVELOPER_DIR"] {
        println!("cargo::rerun-if-env-changed={key}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let object = out.join("macos.o");
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        other => panic!("Unsupported macOS target architecture {other}"),
    };
    let version = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "11.0".into());
    let mut compiler = Command::new("xcrun");
    compiler
        .args(["--sdk", "macosx", "clang", "-arch", arch])
        .arg(format!("-mmacosx-version-min={version}"))
        .args([
            "-fobjc-arc",
            "-fblocks",
            "-Wall",
            "-O2",
            "-c",
            "src/platform/macos.m",
            "-o",
        ])
        .arg(&object);
    assert!(
        compiler.status().expect("Run Xcode's clang").success(),
        "Could not compile macOS integration"
    );
    let status = Command::new("xcrun")
        .args(["libtool", "-static", "-o"])
        .arg(out.join("libopennf_native.a"))
        .arg(object)
        .status()
        .expect("Run Xcode's libtool");
    assert!(status.success(), "Could not archive macOS integration");
    println!("cargo::rustc-link-search=native={}", out.display());
    println!("cargo::rustc-link-lib=static=opennf_native");
    for framework in [
        "AppKit",
        "Foundation",
        "UniformTypeIdentifiers",
        "AVFoundation",
        "CoreMedia",
        "CoreGraphics",
        "CoreText",
        "ImageIO",
        "QuickLookThumbnailing",
    ] {
        println!("cargo::rustc-link-lib=framework={framework}");
    }
}
