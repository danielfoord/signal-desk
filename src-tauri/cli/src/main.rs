//! The same use cases as the window, from a terminal. Alerts only.

use clap::{Parser, Subcommand};
use signaldesk_application::{AppError, Desk, Group, Terms, Tested, describe, ports::SignInStep};
use signaldesk_domain::backtest::Report;
use std::{path::PathBuf, process::ExitCode};

#[derive(Parser)]
struct Cli {
    /// Where settings, candles and the journal are kept.
    #[arg(long, default_value = "signal-desk-data")]
    folder: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Sign in to Claude in the browser.
    Login,
    /// Get candles from MetaTrader, which has to be open with SignalDesk's service running.
    Fetch,
    /// Signals for the latest closed candle (needs a sign-in unless --no-claude).
    Signal {
        #[arg(long)]
        no_claude: bool,
    },
    /// Backtest every instrument with the strategy it follows.
    Backtest {
        /// In one account that they share, not each in its own.
        #[arg(long)]
        together: bool,
    },
}

/// Prints how many signals came to less than the smallest lot, which would otherwise look like a strategy that does little.
fn too_small(report: &Report) {
    for t in &report.too_small {
        println!(
            "{:<9} {} signals were smaller than the smallest lot: £{:.0} was allowed, and the lot was worth £{:.0}",
            t.symbol.to_string(),
            t.signals,
            t.allowed,
            t.worth
        );
    }
}

/// Prints what went wrong for single instruments; any of it makes the run fail.
fn report(problems: &[(String, AppError)]) -> ExitCode {
    for (symbol, e) in problems {
        eprintln!("{symbol}: {e}");
    }
    if problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn run(desk: &Desk, command: Command) -> Result<ExitCode, AppError> {
    match command {
        Command::Login => {
            let mut said = false;
            desk.sign_in(&mut |step| match step {
                SignInStep::Downloading(_) if said => {}
                SignInStep::Downloading(_) => {
                    said = true;
                    eprintln!("Downloading Anthropic's sign-in tool…");
                }
                SignInStep::InBrowser => eprintln!("Finish in your browser…"),
            })?;
            println!("Signed in.");
            Ok(ExitCode::SUCCESS)
        }
        Command::Fetch => Ok(report(&desk.refresh(desk.settings()?.timeframe)?)),
        Command::Signal { no_claude } => {
            let done = desk.analyse(desk.settings()?.timeframe, !no_claude)?;
            for outcome in &done.outcomes {
                let known = if outcome.known { " (already journalled)" } else { "" };
                let waiting = match outcome.waiting.as_ref().and_then(|w| w.until) {
                    Some(until) => format!(" (look again after {until} UTC)"),
                    None => String::new(),
                };
                println!("{}{known}{waiting}\n", describe(&outcome.signal));
            }
            Ok(report(&done.problems))
        }
        Command::Backtest { together: true } => {
            let view = desk.backtest_together(Group::Watchlist(desk.settings()?.timeframe), None, Tested::Followed, &Terms::default())?;
            println!("{:<9} {:>7} {:>8} {:>9}  strategy", "symbol", "trades", "no room", "account%");
            for m in &view.members {
                println!(
                    "{:<9} {:>7} {:>8} {:>9.1}  {}",
                    m.part.symbol.to_string(),
                    m.part.trades,
                    m.part.no_room,
                    m.part.account_pct,
                    m.strategy
                );
            }
            too_small(&view.report);
            for l in &view.left_out {
                println!("{:<9} left out: {}", l.symbol, l.why);
            }
            let Some(s) = view.report.stats else {
                println!("\nNo figures: no instrument could take part");
                return Ok(ExitCode::SUCCESS);
            };
            println!(
                "\nOne account: {:.1}% in total, {:.1}% a year, worst drop {:.1}%, {:.0}% in use on average. Holding all: {:.1}%",
                s.total_return_pct, s.cagr_pct, s.max_drawdown_pct, view.in_use_pct, s.buy_hold_pct
            );
            Ok(ExitCode::SUCCESS)
        }
        Command::Backtest { together: false } => {
            let settings = desk.settings()?;
            println!(
                "{:<9} {:>6} {:>9} {:>9} {:>8} {:>7} {:>7} {:>6}",
                "symbol", "bars", "return%", "hold%", "maxDD%", "sharpe", "trades", "win%"
            );
            let (mut problems, mut reports) = (Vec::new(), Vec::new());
            for i in &settings.instruments {
                match desk.backtest(&i.symbol, settings.timeframe, None, Tested::Followed, &Terms::default()) {
                    Ok(r) => {
                        let Some(s) = &r.report.stats else {
                            println!("{:<9} no figures: {} positions without a stop", i.symbol.to_string(), r.report.without_stop);
                            continue;
                        };
                        println!(
                            "{:<9} {:>6} {:>9.1} {:>9.1} {:>8.1} {:>7.2} {:>7} {:>6.0}",
                            i.symbol.to_string(),
                            s.bars,
                            s.total_return_pct,
                            s.buy_hold_pct,
                            s.max_drawdown_pct,
                            s.sharpe,
                            s.trades,
                            s.win_rate_pct
                        );
                        reports.push(r.report);
                    }
                    Err(e) => problems.push((i.symbol.to_string(), e)),
                }
            }
            reports.iter().for_each(too_small);
            Ok(report(&problems))
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let desk = signaldesk_infrastructure::desk(&cli.folder);
    run(&desk, cli.command).unwrap_or_else(|e| {
        eprintln!("error: {e}");
        ExitCode::FAILURE
    })
}
