// actify-rs entry point
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    actify_rs::run_cli()
}
