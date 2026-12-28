//! Build only the 32-bit speedpatch32.dll (CMake -A Win32).
//! DZSSPEED_SKIP_DLL_COPY keeps a signed DLL in place.

use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

fn dll_copy_disabled() -> bool {
    env::var_os("DZSSPEED_SKIP_DLL_COPY").is_some()
}

fn copy_if_changed(src: &PathBuf, dst: &PathBuf) -> io::Result<()> {
    if dll_copy_disabled() {
        println!("cargo:warning=DZSSPEED_SKIP_DLL_COPY set; leaving {} untouched", dst.display());
        return Ok(());
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    if dst.exists() && fs::read(src)? == fs::read(dst)? {
        return Ok(());
    }
    fs::copy(src, dst).map(|_| ())
}

fn main() {
    println!("cargo:rerun-if-changed=../../speedpatch/");
    println!("cargo:rerun-if-changed=../../third_party/minhook/");
    println!("cargo:rerun-if-env-changed=DZSSPEED_SKIP_DLL_COPY");
    println!("cargo:rerun-if-env-changed=PROFILE");
    println!("cargo:rerun-if-env-changed=CMAKE");

    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if target_arch != "x86" {
        println!(
            "cargo:warning=speedpatch32.dll is built only for i686-pc-windows-msvc (got {target_arch})"
        );
        return;
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".into());
    let build_type = if profile == "release" { "Release" } else { "Debug" };
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let project_dir = manifest_dir.join("../../speedpatch");
    let target_root = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .map(|path| {
            if path.is_absolute() {
                path
            } else {
                manifest_dir.join("../..").join(path)
            }
        })
        .unwrap_or_else(|| manifest_dir.join("../../target"));
    let out_root = target_root.join("speedpatch32-build");

    // PATH can resolve cmake.exe to Visual Studio 2019, which has no
    // Visual Studio 17 2022 generator. Respect an explicit CMAKE override;
    // otherwise query vswhere -latest (across ProgramFiles(x86) and common
    // install drives) for the 2022 cmake, falling back to cmake on PATH.
    if let Some(cmake_exe) = find_cmake() {
        env::set_var("CMAKE", &cmake_exe);
    }
    let dst = cmake::Config::new(&project_dir)
        .out_dir(&out_root)
        .target("i686-pc-windows-msvc")
        .generator("Visual Studio 17 2022")
        .define("CMAKE_BUILD_TYPE", build_type)
        .build();

    let bin_src = dst.join("bin").join("speedpatch32.dll");
    if !bin_src.is_file() {
        panic!("cmake did not produce {}", bin_src.display());
    }

    let profile_dir = if profile == "release" { "release" } else { "debug" };
    let bin_dst = target_root
        .join("i686-pc-windows-msvc")
        .join(profile_dir)
        .join("speedpatch32.dll");
    for dst in [&bin_dst, &target_root.join(profile_dir).join("speedpatch32.dll")] {
        copy_if_changed(&bin_src, dst).unwrap_or_else(|error| {
            panic!("copy {} -> {} failed: {error}", bin_src.display(), dst.display())
        });
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    copy_if_changed(&bin_src, &out_dir.join("speedpatch32.dll")).unwrap_or_else(|error| {
        panic!("copy speedpatch32.dll into OUT_DIR failed: {error}")
    });
    println!("cargo:rustc-env=SPEEDPATCH32_DLL={}", bin_dst.display());
}

fn find_vswhere() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(pf86) = env::var_os("ProgramFiles(x86)") {
        candidates.push(
            PathBuf::from(pf86).join(r"Microsoft Visual Studio\Installer\vswhere.exe"),
        );
    }
    for drive in ["C", "D", "E"] {
        candidates.push(PathBuf::from(format!(
            r"{drive}:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe"
        )));
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn find_cmake() -> Option<PathBuf> {
    if let Some(explicit) = env::var_os("CMAKE") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Some(vswhere) = find_vswhere() {
        let output = std::process::Command::new(&vswhere)
            .args([
                "-latest",
                "-products",
                "*",
                "-requires",
                "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                "-find",
                r"Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe",
            ])
            .output();
        if let Ok(output) = output {
            if output.status.success() {
                if let Some(path) = String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .map(str::trim)
                    .find(|line| line.to_ascii_lowercase().ends_with("cmake.exe"))
                    .map(PathBuf::from)
                    .filter(|p| p.is_file())
                {
                    return Some(path);
                }
            }
        }
    }
    None
}
