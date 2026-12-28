use std::{env, path::PathBuf, process::Command};

fn run(tool: &str, args: &[&str], outputs: &[&std::path::Path]) {
    let status = Command::new("xcrun")
        .arg("--sdk")
        .arg("macosx")
        .arg(tool)
        .args(args)
        .args(outputs)
        .status()
        .expect("run macOS native build tool");
    assert!(status.success(), "{tool} failed to build the web preview");
}

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN/../lib/titora");
    }
    println!("cargo:rerun-if-changed=native/web_preview.m");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    println!("cargo:rerun-if-env-changed=SDKROOT");
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let obj = out.join("web_preview.o");
    let lib = out.join("libtitora_web_preview.a");
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        arch => panic!("unsupported macOS architecture {arch:?}"),
    };
    run(
        "clang",
        &[
            "-arch",
            arch,
            "-fobjc-arc",
            "-c",
            "native/web_preview.m",
            "-o",
        ],
        &[&obj],
    );
    run("ar", &["rcs"], &[&lib, &obj]);
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=titora_web_preview");
    for framework in ["Quartz", "WebKit", "AppKit", "Foundation"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
