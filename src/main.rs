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
    let default_language = platform::system_language();
    let loaded = settings::Settings::load(default_language);
    let save_settings = loaded.is_ok();
    let settings = loaded.unwrap_or_else(|_| settings::Settings {
        language: default_language,
        ..settings::Settings::default()
    });
    i18n::init(settings.language);
    // A launch into the tray keeps its window hidden, so the tray has to exist before it does.
    // Any other launch shows the window first and the tray icon with its first update.
    let tray_launch = std::env::args_os().skip(1).any(|arg| arg == "--tray");
    if tray_launch {
        desktop.start_tray();
    }
    let active_fonts = fonts::resolve_current(&settings.font);
    let options = settings
        .window_with(app::base_options(), &active_fonts)
        .visible(!(tray_launch && desktop.has_tray()));
    // The mailbox is read on a thread of its own: the window shows while a large one is indexed.
    cpui::run(
        options,
        app::Posta::new(desktop, settings, save_settings, active_fonts),
    )?;
    Ok(())
}
