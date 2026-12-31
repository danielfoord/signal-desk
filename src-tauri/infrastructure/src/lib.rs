//! The real things behind the application's ports.

mod ant;
mod calendar;
mod claude;
mod claude_code;
mod exports;
mod files;
mod http;
mod keychain;
mod metatrader;
mod mql5;
mod pine;
mod program;
mod sample;
mod scripts;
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
pub use metatrader::MetaTrader;
pub use mql5::indicator;
pub use sample::Sample;
pub use scripts::Rhai;
pub use webhook::HttpWebhook;

use chrono::{NaiveDateTime, Utc};
use signaldesk_application::{
    Desk, PortError,
    ports::{Clock, Feed, Fetched, MarketData, Moving, Secret, Secrets},
};
use signaldesk_domain::market::{Instrument, Symbol, Timeframe};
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
    // Older versions had candles from another source in `candles` and `rates`. They stay there, and MetaTrader's
    // get those from before their first one.
    let candles = folder.join("metatrader");
    Desk {
        settings: Box::new(TomlSettings::new(folder.join("settings.toml"))),
        candles: Box::new(CsvCandles::new(candles.join("watchlist")).or(folder.join("candles"))),
        journal: Box::new(JsonlJournal::new(folder.join("journal.jsonl"))),
        secrets: Box::new(Keychain::system()),
        account: Box::new(Ant::new(folder.join("ant"))),
        tools: Box::new(ClaudeCode::system()),
        market: Box::new(MetaTrader::system()),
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
        rotation_candles: Box::new(CsvCandles::new(candles.join("rotation")).or_apart(folder.join("rotation"))),
        rotation_journal: Box::new(JsonlRotation::new(folder.join("rotation.jsonl"))),
        rate_candles: Box::new(CsvCandles::new(candles.join("rates"))),
        asked: Default::default(),
    }
}

/// Stands where the keychain is, for a program that has no business with keys.
struct NoSecrets;

impl Secrets for NoSecrets {
    fn get(&self, _: Secret) -> Result<Option<String>, PortError> {
        Err(PortError("keys are only read by SignalDesk's window".into()))
    }

    fn set(&self, _: Secret, _: Option<&str>) -> Result<(), PortError> {
        Err(PortError("keys are only kept from SignalDesk's Settings".into()))
    }
}

/// Stands where MetaTrader is, for a program that goes by the candles that are stored.
struct NoMarket;

fn only_the_window<T>() -> Result<T, PortError> {
    Err(PortError("only SignalDesk's window gets candles. Open the chart there first".into()))
}

impl MarketData for NoMarket {
    fn ready(&self) -> Result<(), PortError> {
        only_the_window()
    }

    fn fetch(&self, _: &Instrument, _: Timeframe, _: usize) -> Result<Fetched, PortError> {
        only_the_window()
    }

    fn live(&self, _: &[(Symbol, Timeframe)]) -> Result<Option<Vec<Moving>>, PortError> {
        Ok(None)
    }
    fn feed(&self) -> Result<Feed, PortError> {
        only_the_window()
    }

    fn add(&self) -> Result<(), PortError> {
        only_the_window()
    }
}

/// The same application on the same files, without the keychain, which the system asks the user about, and without MetaTrader.
pub fn desk_without_keys(folder: &Path) -> Desk {
    Desk { secrets: Box::new(NoSecrets), market: Box::new(NoMarket), ..desk(folder) }
}

#[cfg(test)]
pub(crate) fn scratch(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("signaldesk-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}
