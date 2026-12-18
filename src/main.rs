#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod account;
mod app;
mod cache;
mod catalog;
mod components;
mod diagnostics;
mod folders;
mod fonts;
mod i18n;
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
    let Some(mut desktop) = platform::Desktop::acquire()? else {
        return Ok(());
    };
    let settings = settings::Settings::load();
    i18n::init(settings.as_ref().map(|s| s.language).unwrap_or_default());
    desktop.start_tray();
    let active_fonts = fonts::resolve_current(
        settings
            .as_ref()
            .map(|s| &s.font)
            .unwrap_or(&settings::FontChoice::Recommended),
    );
    let options = settings
        .as_ref()
        .cloned()
        .unwrap_or_default()
        .window_with(app::base_options(), &active_fonts)
        .visible(!(desktop.has_tray() && std::env::args_os().any(|arg| arg == "--tray")));
    cpui::run(options, app::Posta::new(desktop, settings, active_fonts))?;
    Ok(())
}
