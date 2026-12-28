use crate::ports::Secret;
use signaldesk_domain::DomainError;
use std::fmt;

/// An adapter couldn't do its job. The message is shown to the user, so it must never hold a key or a secret address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortError(pub String);

impl fmt::Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PortError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppError {
    Domain(DomainError),
    Port(PortError),
    MissingSecret(Secret),
    NoData(String),
    /// The rotation can't be tested without a year of its first fund.
    NoFund(String),
    /// Lots can't be counted without what a pound is in the currency of the price.
    NoRate {
        symbol: String,
        pair: String,
        why: String,
    },
    SignedOut,
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Domain(e) => e.fmt(f),
            Self::Port(e) => e.fmt(f),
            Self::MissingSecret(s) => write!(f, "no {}: add it in Settings", s.title()),
            Self::SignedOut => f.write_str("not signed in to Claude: sign in from Settings"),
            Self::NoFund(symbol) => {
                write!(
                    f,
                    "it takes a year of candles of {symbol}, the rotation's first fund: get the funds' candles on the Rotation screen"
                )
            }
            Self::NoRate { symbol, pair, why } => {
                write!(f, "lots of {symbol} need the rate of {pair}: {why}. Set the smallest lot to 0 to test it in any size")
            }
            Self::NoData(symbol) => {
                write!(f, "no candles for {symbol} yet: Fetch and analyse gets them, for the timeframe on the chart")
            }
        }
    }
}

impl std::error::Error for AppError {}

impl From<DomainError> for AppError {
    fn from(e: DomainError) -> Self {
        Self::Domain(e)
    }
}

impl From<PortError> for AppError {
    fn from(e: PortError) -> Self {
        Self::Port(e)
    }
}
