#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod account;
mod app;
mod catalog;
mod components;
mod folders;
mod mail;
mod organize;
mod outbox;
mod platform;
mod pop;
mod settings;
mod sync;
mod zh;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(desktop) = platform::Desktop::acquire()? else {
        return Ok(());
    };
    let settings = settings::Settings::load();
    let options = settings
        .as_ref()
        .cloned()
        .unwrap_or_default()
        .window(app::options());
    cpui::run(options, app::Posta::new(desktop, settings))?;
    Ok(())
}
