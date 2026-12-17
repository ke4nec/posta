#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod account;
mod app;
mod cache;
mod catalog;
mod components;
mod diagnostics;
mod folders;
mod mail;
mod organize;
mod outbox;
mod platform;
mod pop;
mod reminders;
mod settings;
mod storage;
mod sync;
mod zh;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args_os()
        .skip(1)
        .eq([std::ffi::OsString::from("--remove-local-data")])
    {
        if platform::uninstall::remove().is_err() {
            std::process::exit(1);
        }
        return Ok(());
    }
    let Some(desktop) = platform::Desktop::acquire()? else {
        return Ok(());
    };
    let settings = settings::Settings::load();
    let options = settings
        .as_ref()
        .cloned()
        .unwrap_or_default()
        .window(app::options())
        .visible(!(desktop.has_tray() && std::env::args_os().any(|arg| arg == "--tray")));
    cpui::run(options, app::Posta::new(desktop, settings))?;
    Ok(())
}
