//! The real things behind the application's ports.

mod ant;
mod calendar;
mod claude;
mod claude_code;
mod exports;
mod files;
mod http;
mod keychain;
mod mql5;
mod pine;
mod program;
mod sample;
mod scripts;
mod twelve_data;
mod webhook;

#[cfg(test)]
mod server;

pub use ant::Ant;
pub use calendar::ForexFactory;
pub use claude::Anthropic;
pub use claude_code::ClaudeCode;
pub use exports::Exports;
pub use files::{CsvCandles, JsonCalendar, JsonRequests, JsonSentiments, JsonlJournal, JsonlRotation, TomlSettings};
pub use keychain::{Keychain, Vault};
pub use mql5::indicator;
pub use sample::Sample;
pub use scripts::Rhai;
pub use twelve_data::TwelveData;
pub use webhook::HttpWebhook;

use chrono::{NaiveDateTime, Utc};
use signaldesk_application::{
    Desk, PortError,
    ports::{Clock, Secret, Secrets},
};
use std::path::{Path, PathBuf};

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> NaiveDateTime {
        Utc::now().naive_utc()
    }
}

/// Where the user looks for files.
fn downloads() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join("Downloads")).filter(|folder| folder.is_dir())
}

/// The application with its real adapters, keeping everything in `folder`.
pub fn desk(folder: &Path) -> Desk {
    Desk {
        settings: Box::new(TomlSettings::new(folder.join("settings.toml"))),
        candles: Box::new(CsvCandles::new(folder.join("candles"))),
        journal: Box::new(JsonlJournal::new(folder.join("journal.jsonl"))),
        secrets: Box::new(Keychain::system()),
        account: Box::new(Ant::new(folder.join("ant"))),
        tools: Box::new(ClaudeCode::system()),
        market: Box::new(TwelveData::default()),
        claude: Box::new(Anthropic::default()),
        webhook: Box::new(HttpWebhook),
        sample: Box::new(Sample),
        clock: Box::new(SystemClock),
        sentiments: Box::new(JsonSentiments::new(folder.join("sentiment"))),
        calendar_feed: Box::new(ForexFactory::default()),
        calendar_store: Box::new(JsonCalendar::new(folder.join("calendar.json"))),
        exporter: Box::new(Exports::new(downloads().unwrap_or_else(|| folder.join("exports")))),
        scripts: Box::new(Rhai),
        requests: Box::new(JsonRequests::new(folder.join("show.json"))),
        rotation_candles: Box::new(CsvCandles::new(folder.join("rotation"))),
        rotation_journal: Box::new(JsonlRotation::new(folder.join("rotation.jsonl"))),
        rate_candles: Box::new(CsvCandles::new(folder.join("rates"))),
    }
}

/// Stands where the keychain is, for a program that has no business with keys. Without them nothing is downloaded either.
struct NoSecrets;

impl Secrets for NoSecrets {
    fn get(&self, _: Secret) -> Result<Option<String>, PortError> {
        Err(PortError("nothing is downloaded from here: open it in SignalDesk first, which gets its candles".into()))
    }

    fn set(&self, _: Secret, _: Option<&str>) -> Result<(), PortError> {
        Err(PortError("keys are only kept from SignalDesk's Settings".into()))
    }
}

/// The same application on the same files, without the keychain. The system asks the user before a program may read it.
pub fn desk_without_keys(folder: &Path) -> Desk {
    Desk { secrets: Box::new(NoSecrets), ..desk(folder) }
}

#[cfg(test)]
pub(crate) fn scratch(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("signaldesk-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}
