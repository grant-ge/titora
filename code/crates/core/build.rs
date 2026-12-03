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
        .compile("docone_cairo_print");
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

fn main() {
    println!("cargo:rerun-if-changed=src/native/print_span.h");
    println!("cargo:rerun-if-changed=src/native/cairo_print.c");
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
        cc::Build::new().file(file).compile("docone_file_location");
    }
    // The macOS SDK exports the parser and its GFM extensions in one library.
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") => println!("cargo:rustc-link-lib=cmark-gfm"),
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
            .file(annotations)
            .file(assembly)
            .file("src/native/trash.m")
            .flag("-fobjc-arc")
            .compile("docone_pdf");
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
