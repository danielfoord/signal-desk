//! The window around the use cases: commands, the scheduled look and updates. No rules live here.

mod commands;
#[cfg(target_os = "macos")]
mod menu;
mod outside;
mod schedule;
mod updates;

use signaldesk_application::Desk;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
#[cfg(target_os = "macos")]
use tauri::Emitter;
use tauri::Manager;

/// What the commands work with.
#[derive(Clone)]
pub struct App {
    pub desk: Arc<Desk>,
    /// One analysis at a time, or a signal could be journalled twice.
    pub analysing: Arc<Mutex<()>>,
}

fn context() -> tauri::Context {
    tauri::generate_context!()
}

/// The folder of the window, for a program without one.
fn folder(identifier: &str) -> Option<PathBuf> {
    std::env::var_os("SIGNAL_DESK_DATA").map(PathBuf::from).or_else(|| Some(dirs::data_dir()?.join(identifier)))
}

/// Strategies and backtests for Claude Code, on the window's files.
pub fn serve() {
    let done = folder(&context().config().identifier)
        .ok_or_else(|| "no folder for SignalDesk's files".into())
        .and_then(|f| signaldesk_mcp::serve(&f));
    if let Err(e) = done {
        eprintln!("SignalDesk's MCP server stopped: {e}");
        std::process::exit(1);
    }
}

pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Offer::default())
        .setup(|app| {
            // The smoke test of a release points this somewhere empty.
            let folder = match std::env::var_os("SIGNAL_DESK_DATA") {
                Some(folder) => folder.into(),
                None => app.path().app_data_dir()?,
            };
            let state = App { desk: Arc::new(signaldesk_infrastructure::desk(&folder)), analysing: Arc::default() };
            schedule::start(app.handle().clone(), state.clone());
            outside::start(app.handle().clone(), state.clone());
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::settings,
            commands::save_settings,
            commands::secrets_set,
            commands::set_secret,
            commands::fetch_and_analyse,
            commands::signed_in,
            commands::sign_in,
            commands::sign_out,
            commands::ask,
            commands::watchlist,
            commands::chart,
            commands::live,
            commands::catch_up,
            commands::backtest,
            commands::backtest_together,
            commands::presets,
            commands::strategy_code,
            commands::check_strategy,
            commands::draft_strategy,
            commands::export_mql5,
            commands::export_pine,
            commands::rotation,
            commands::update_rotation,
            commands::scorecard,
            commands::agenda,
            commands::sentiment,
            commands::last_sentiment,
            commands::next_run,
            commands::asked_to_show,
            commands::claude_code,
            commands::connect_claude_code,
            commands::metatrader,
            commands::add_to_metatrader,
            updates::about_updates,
            updates::set_auto_update,
            updates::check_update,
            updates::install_update,
        ]);
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu::create).on_menu_event(|app, event| {
        let _ = app.emit("menu", event.id().0.as_str());
    });
    if let Err(e) = builder.run(context()) {
        eprintln!("SignalDesk couldn't start: {e}");
        std::process::exit(1);
    }
}
