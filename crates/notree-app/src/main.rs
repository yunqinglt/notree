mod app;
mod canvas;
mod find;
mod git_ui;
mod inspector;
mod markdown;
mod settings;
mod sidebar;
mod source;
mod source_dialog;
mod toolbar;
mod web;

use std::path::PathBuf;

fn main() -> gtk::glib::ExitCode {
    let argument = std::env::args_os().nth(1);
    if argument.as_deref() == Some(std::ffi::OsStr::new("--version")) {
        println!("Notree {}", env!("CARGO_PKG_VERSION"));
        return gtk::glib::ExitCode::SUCCESS;
    }
    settings::initialize();
    if argument.as_deref() == Some(std::ffi::OsStr::new("--choose-workspace")) {
        return app::run(None);
    }
    let workspace = argument
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("NOTREE_WORKSPACE").map(PathBuf::from))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));

    app::run(Some(workspace))
}
