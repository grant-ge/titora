use std::{
    env,
    path::{Path, PathBuf},
};

fn cairo_print(prefix: &Path, windows: bool) {
    let mut cc = cc::Build::new();
    let include = prefix.join("include");
    cc.include(&include)
        .include(prefix.join("lib/glib-2.0/include"));
    for dir in [
        "pango-1.0",
        "cairo",
        "glib-2.0",
        "harfbuzz",
        "freetype2",
        "fribidi",
    ] {
        cc.include(include.join(dir));
    }
    if windows {
        cc.flag("/std:c11");
    }
    cc.file("src/native/cairo_print.c")
        .compile("titora_cairo_print");
    println!(
        "cargo:rustc-link-search=native={}",
        prefix.join("lib").display()
    );
    for lib in [
        "pangocairo-1.0",
        "pango-1.0",
        "gobject-2.0",
        "glib-2.0",
        "cairo",
        "turbojpeg",
    ] {
        println!("cargo:rustc-link-lib=dylib={lib}");
    }
}

fn generate_registry() {
    println!("cargo:rerun-if-changed=formats.json");
    let formats: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("formats.json")).unwrap();
    let mut extensions = std::collections::BTreeSet::new();
    let mut ids = std::collections::BTreeSet::new();
    let mut sources = Vec::new();
    let mut output = String::from("pub static FORMATS: &[Format] = &[\n");
    for format in formats {
        let id = format["id"].as_str().unwrap();
        assert!(ids.insert(id.to_owned()), "duplicate format ID {id}");
        let adapter = format["adapter"].as_str().unwrap();
        let view = format["view"].as_str().unwrap_or("Default");
        let suffixes: Vec<_> = format["extensions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|ext| ext.as_str().unwrap())
            .collect();
        for ext in &suffixes {
            assert!(
                ext.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                    && extensions.insert(ext.to_string()),
                "invalid or duplicate extension {ext}"
            );
            if adapter == "Source" {
                sources.push(ext.to_string());
            }
        }
        output.push_str(&format!("Format {{ id: {id:?}, extensions: &{suffixes:?}, adapter: Adapter::{adapter}, view: View::{view} }},\n"));
    }
    output.push_str(&format!(
        "];\npub const TEXT_PREVIEW_EXTENSIONS: &[&str] = &{sources:?};\n"
    ));
    std::fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("formats.rs"),
        output,
    )
    .unwrap();
}

fn main() {
    generate_registry();
    println!("cargo:rerun-if-changed=src/native/print_span.h");
    println!("cargo:rerun-if-changed=src/native/cairo_print.c");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        let flags = std::process::Command::new("pkg-config")
            .args(["--cflags", "pangocairo"])
            .output()
            .expect("pkg-config for Pango/Cairo");
        assert!(
            flags.status.success(),
            "install libpango1.0-dev and libcairo2-dev"
        );
        let mut native = cc::Build::new();
        for flag in std::str::from_utf8(&flags.stdout)
            .unwrap()
            .split_whitespace()
        {
            native.flag(flag);
        }
        native
            .file("src/native/cairo_print.c")
            .compile("titora_cairo_print");
        for lib in [
            "pangocairo-1.0",
            "pango-1.0",
            "gobject-2.0",
            "glib-2.0",
            "cairo",
        ] {
            println!("cargo:rustc-link-lib={lib}");
        }
        let pdfium = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap())
            .join("../../target/dependencies/pdfium-linux");
        println!("cargo:rustc-link-search=native={}", pdfium.display());
        println!(
            "cargo:rerun-if-changed={}",
            pdfium.join("libpdfium.so").display()
        );
    }
    let cairo_validation = env::var_os("CARGO_FEATURE_CAIRO_PRINT_VALIDATION").is_some();
    let target = env::var("CARGO_CFG_TARGET_OS").unwrap();
    if target == "macos" && cairo_validation {
        println!("cargo:rerun-if-env-changed=DOCONE_PRINT_PREFIX");
        let prefix = env::var_os("DOCONE_PRINT_PREFIX")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/opt/homebrew"));
        cairo_print(&prefix, false);
    }
    if target == "windows" && env::var("HOST") == env::var("TARGET") {
        println!("cargo:rerun-if-env-changed=VCPKG_ROOT");
        let prefix = PathBuf::from(env::var_os("VCPKG_ROOT").expect("set VCPKG_ROOT"))
            .join("installed/x64-windows");
        cairo_print(&prefix, true);
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let file = "src/native/file_location.c";
        println!("cargo:rerun-if-changed={file}");
        cc::Build::new().file(file).compile("titora_file_location");
    }
    println!("cargo:rerun-if-env-changed=TITORA_CMARK_STATIC_DIR");
    // The macOS SDK exports the parser and its GFM extensions in one library.
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") => println!("cargo:rustc-link-lib=cmark-gfm"),
        Ok("linux") if env::var_os("TITORA_CMARK_STATIC_DIR").is_some() => {
            // Debian and Ubuntu use different SONAMEs for these libraries.
            // Keep the parser and its GFM extensions in the same executable.
            let dir = PathBuf::from(env::var_os("TITORA_CMARK_STATIC_DIR").unwrap());
            println!("cargo:rustc-link-search=native={}", dir.display());
            for name in ["cmark-gfm-extensions", "cmark-gfm"] {
                let archive = dir.join(format!("lib{name}.a"));
                assert!(archive.is_file(), "missing {}", archive.display());
                println!("cargo:rerun-if-changed={}", archive.display());
                println!("cargo:rustc-link-lib=static={name}");
            }
        }
        Ok("windows") => {
            #[cfg(windows)]
            vcpkg::find_package("cmark-gfm")
                .expect("install cmark-gfm in the matching vcpkg triplet");
            #[cfg(not(windows))]
            {
                println!("cargo:rustc-link-lib=cmark-gfm-extensions");
                println!("cargo:rustc-link-lib=cmark-gfm");
            }
        }
        _ => {
            println!("cargo:rustc-link-lib=cmark-gfm-extensions");
            println!("cargo:rustc-link-lib=cmark-gfm");
        }
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let source = "src/native/quartz_pdf.m";
        println!("cargo:rerun-if-changed={source}");
        println!("cargo:rerun-if-changed=src/native/ocr.m");
        println!("cargo:rerun-if-changed=src/native/pdf_form.m");
        let reader = "src/native/pdf_reader.m";
        println!("cargo:rerun-if-changed={reader}");
        let annotations = "src/native/pdf_annotations.m";
        println!("cargo:rerun-if-changed={annotations}");
        println!("cargo:rerun-if-changed=src/native/trash.m");
        let assembly = "src/native/pdf_assembly.m";
        println!("cargo:rerun-if-changed={assembly}");
        let mut native = cc::Build::new();
        if !cairo_validation {
            native.file(source);
        }
        native
            .file(reader)
            .file("src/native/pdf_form.m")
            .file("src/native/ocr.m")
            .file(annotations)
            .file(assembly)
            .file("src/native/trash.m")
            .flag("-fobjc-arc")
            .compile("titora_pdf");
        for framework in [
            "Foundation",
            "CoreText",
            "CoreGraphics",
            "ImageIO",
            "PDFKit",
            "AppKit",
            "CoreFoundation",
        ] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}
