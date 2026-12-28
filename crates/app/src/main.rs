#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

mod runtime;

fn main() {
    if let Err(error) = runtime::run() {
        eprintln!("DzsSpeedy failed: {error}");
    }
}
