use std::path::PathBuf;
use std::process::Command;

pub fn find_cmake() -> PathBuf {
    if let Some(cmake) = std::env::var_os("CMAKE").map(PathBuf::from) {
        if cmake.is_file() {
            return cmake;
        }
    }
    let mut vswhere_candidates = Vec::new();
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
        vswhere_candidates.push(
            PathBuf::from(pf86).join(r"Microsoft Visual Studio\Installer\vswhere.exe"),
        );
    }
    for drive in ["C", "D", "E"] {
        vswhere_candidates.push(PathBuf::from(format!(
            r"{drive}:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe"
        )));
    }
    for vswhere in vswhere_candidates.into_iter().filter(|path| path.is_file()) {
        if let Ok(out) = Command::new(&vswhere)
            .args([
                "-latest",
                "-products",
                "*",
                "-requires",
                "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                "-find",
                r"Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe",
            ])
            .output()
        {
            if let Some(path) = String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(str::trim)
                .find(|line| line.to_ascii_lowercase().ends_with("cmake.exe"))
                .map(PathBuf::from)
                .filter(|path| path.is_file())
            {
                return path;
            }
        }
    }
    PathBuf::from("cmake")
}
