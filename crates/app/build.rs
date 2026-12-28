use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=ui/app.slint");
    println!("cargo:rerun-if-changed=../../../src-tauri/icons/icon.png");
    println!("cargo:rerun-if-changed=../../../src-tauri/icons/icon.ico");
    println!("cargo:rerun-if-changed=../../../src-tauri/windows/app.manifest");

    slint_build::compile_with_config(
        "ui/app.slint",
        slint_build::CompilerConfiguration::new().with_style("fluent-dark".into()),
    )
    .expect("failed to compile Slint UI");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_root = manifest_dir.join("../..");
    let manifest = repo_root.join("src-tauri/windows/app.manifest");
    let icon = repo_root.join("src-tauri/icons/icon.ico");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("dzsspeedy.rc");
    let rc = format!(
        "1 24 \"{}\"\n1 ICON \"{}\"\n",
        rc_escape(&manifest),
        rc_escape(&icon)
    );
    fs::write(&rc_path, rc).expect("failed to write Windows resource script");

    embed_resource::compile_for(&rc_path, ["DzsSpeedy"], embed_resource::NONE)
        .manifest_required()
        .expect("failed to compile DzsSpeedy Windows resources");
}

fn rc_escape(path: &std::path::Path) -> String {
    path.to_string_lossy().replace('\\', "\\\\")
}
