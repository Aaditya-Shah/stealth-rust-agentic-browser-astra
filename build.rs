// Owned by the packaging agent: embeds the Windows icon, version info and application manifest
// (assets/brand/aster.rc) into aster.exe. Does nothing for non-Windows targets.
//
// Works natively on Windows (MSVC rc.exe or MinGW windres) and when cross-compiling from Linux
// to x86_64-pc-windows-gnu (x86_64-w64-mingw32-windres).

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for f in ["aster.rc", "aster.ico", "aster.manifest"] {
        println!("cargo:rerun-if-changed=assets/brand/{f}");
    }

    // CARGO_CFG_TARGET_OS is the *target* OS (build scripts always run on the host).
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let brand = manifest_dir.join("assets").join("brand");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    // Version numbers for VERSIONINFO, from Cargo.toml. Written as a header (OUT_DIR is on the
    // resource compiler's include path) because quoted -D macros don't survive windres reliably.
    let num = |key: &str| -> u16 {
        env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(0)
    };
    let (major, minor, patch) = (
        num("CARGO_PKG_VERSION_MAJOR"),
        num("CARGO_PKG_VERSION_MINOR"),
        num("CARGO_PKG_VERSION_PATCH"),
    );
    let version: String = env::var("CARGO_PKG_VERSION")
        .unwrap_or_else(|_| format!("{major}.{minor}.{patch}"))
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
        .collect();
    let header = format!(
        "#define ASTER_VER_MAJOR {major}\n\
         #define ASTER_VER_MINOR {minor}\n\
         #define ASTER_VER_PATCH {patch}\n\
         #define ASTER_VER_STR \"{version}\"\n"
    );
    std::fs::write(out_dir.join("aster_version.h"), header).expect("write aster_version.h");

    // assets/brand is added to the include path so aster.rc can name aster.ico and
    // aster.manifest relative to itself with every resource compiler.
    let include_dirs = [brand.as_os_str()];
    let result = embed_resource::compile_for(
        brand.join("aster.rc"),
        ["aster"],
        embed_resource::ParamsIncludeDirs(include_dirs),
    );
    match result {
        embed_resource::CompilationResult::Ok | embed_resource::CompilationResult::NotWindows => {}
        embed_resource::CompilationResult::NotAttempted(why) => {
            // No resource compiler available: the exe still builds, just without an icon.
            println!("cargo:warning=Windows resources not embedded (no resource compiler): {why}");
        }
        embed_resource::CompilationResult::Failed(err) => {
            panic!("failed to compile Windows resources (assets/brand/aster.rc): {err}");
        }
    }
}
