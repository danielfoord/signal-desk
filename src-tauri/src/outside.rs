//! Tells the page what changed outside the window: settings that another program saved, or a backtest it asks to show.

use crate::App;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

const TICK: Duration = Duration::from_secs(1);

pub fn start(handle: AppHandle, app: App) {
    std::thread::spawn(move || {
        let mut known = app.desk.settings().ok();
        loop {
            std::thread::sleep(TICK);
            // The page's own changes come by here too. It knows them already. A file that can't be read is left for the page to find.
            if let Ok(now) = app.desk.settings()
                && known.as_ref() != Some(&now)
            {
                known = Some(now);
                let _ = handle.emit("settings-changed", ());
            }
            // It stays until the page takes it, as the page may not be there yet.
            if app.desk.is_asked_to_show() {
                let _ = handle.emit("asked-to-show", ());
            }
        }
    });
}
