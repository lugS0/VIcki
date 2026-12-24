use std::{env, fs, path::{Path, PathBuf}, process::Command};

include!("../../crates/larp-gpu/src/retired_shaders.rs");

const PACK_EXTENSIONS: &[&str] = &["dxil", "views", "interface", "cbvs", "srvs", "tsrvs", "tuavs"];

fn emit_shipped_shaders() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let shaders_dir = manifest_dir.join("../../shaders/replace");
    println!("cargo:rerun-if-changed=../../crates/larp-gpu/src/retired_shaders.rs");
    println!("cargo:rerun-if-changed={}", shaders_dir.display());

    let mut names: Vec<String> = Vec::new();
    if let Ok(entries) = fs::read_dir(&shaders_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            let shipped = match ext.to_ascii_lowercase().as_str() {
                "hlsl" => path.with_extension("dxil"),
                ext if ext != "dxil" && PACK_EXTENSIONS.contains(&ext) => path,
                _ => continue,
            };
            if let Some(name) = shipped.file_name().and_then(|n| n.to_str()) {
                names.push(name.to_ascii_lowercase());
            }
        }
    }
    // Retired sources may already be gone. Recognize their old files for
    // cleanup without requiring them in the current release pack.
    for stem in RETIRED {
        for ext in PACK_EXTENSIONS {
            names.push(format!("{stem}.{ext}"));
        }
    }
    names.sort();
    names.dedup();

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let mut code = format!("pub(crate) const PACK_EXTENSIONS: &[&str] = &{PACK_EXTENSIONS:?};\n");
    code.push_str("pub(crate) const SHIPPED_SHADERS: &[&str] = &[\n");
    for name in &names {
        code.push_str(&format!("    {name:?},\n"));
    }
    code.push_str("];\n");
    code.push_str("pub(crate) const RELEASE_SHADERS: &[&str] = &[\n");
    for name in &names {
        if let Some((stem, _)) = name.rsplit_once('.') && !RETIRED.contains(&stem) {
            code.push_str(&format!("    {name:?},\n"));
        }
    }
    code.push_str("];\n");
    fs::write(out_dir.join("shipped_shaders.rs"), code).unwrap();
}

fn git_output(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).current_dir(dir).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let val = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!val.is_empty()).then_some(val)
}

fn emit_release_metadata(dir: &Path) {
    let path = dir.join("../../version.toml");
    println!("cargo:rerun-if-changed={}", path.display());
    let metadata: toml::Table = fs::read_to_string(path)
        .expect("read version.toml")
        .parse()
        .expect("parse version.toml");
    assert_eq!(
        metadata["project"]["version"].as_str(),
        Some(env!("CARGO_PKG_VERSION")),
        "Run scripts/set-version.ps1 to synchronize the launcher with version.toml"
    );
    for (variable, field) in [
        ("VICKI_UPSTREAM_VERSION", &metadata["upstream"]["version"]),
        ("VICKI_GAME_VERSION", &metadata["compatibility"]["game"]),
    ] {
        let value = field.as_str().expect("version.toml versions must be strings");
        assert!(
            !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b)),
            "Invalid {variable} in version.toml"
        );
        println!("cargo:rustc-env={variable}={value}");
    }
}

/// Loads every static import from System32 (`LOAD_LIBRARY_SEARCH_SYSTEM32`),
/// never from the launcher's folder, where game mods may have left their own
/// `winmm.dll` or `dxgi.dll`. Windows applies it before `main`, which limits
/// later loads itself (see src/platform/windows/dll_search.rs).
fn limit_imports_to_system32() {
    let target = |key: &str| env::var(key).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") == "windows" && target("CARGO_CFG_TARGET_ENV") == "msvc" {
        println!("cargo:rustc-link-arg-bin=larp-launcher=/DEPENDENTLOADFLAG:0x800");
    }
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    emit_release_metadata(&manifest_dir);
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/icon.png");
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    // On a normal branch, committing advances its ref without changing HEAD.
    if let Some(branch) = git_output(&manifest_dir, &["symbolic-ref", "-q", "HEAD"]) {
        if let Some(path) = git_output(&manifest_dir, &["rev-parse", "--git-path", &branch]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    // Release identity checked by scripts/build-release.ps1 (see apps/larp/build.rs).
    println!("cargo:rerun-if-env-changed=VODKA_BUILD_ID");
    let id = env::var("VODKA_BUILD_ID").ok().filter(|v| !v.is_empty());
    println!("cargo:rustc-env=VODKA_BUILD_ID={}", id.as_deref().unwrap_or("dev"));
    println!("cargo:rerun-if-env-changed=VICKI_BUILD_NUMBER");
    let build_num = env::var("VICKI_BUILD_NUMBER")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| git_output(&manifest_dir, &["rev-list", "--count", "HEAD"]))
        .unwrap_or_else(|| "dev".into());
    println!("cargo:rustc-env=VICKI_BUILD_NUMBER={build_num}");
    println!("cargo:rerun-if-env-changed=VODKA_SOURCE_COMMIT");
    let commit = env::var("VODKA_SOURCE_COMMIT")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| git_output(&manifest_dir, &["rev-parse", "--short=7", "HEAD"]))
        .unwrap_or_else(|| "dev".into());
    println!("cargo:rustc-env=VODKA_SOURCE_COMMIT={commit}");
    emit_shipped_shaders();
    limit_imports_to_system32();
    tauri_build::build();
}
