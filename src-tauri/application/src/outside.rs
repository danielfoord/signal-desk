//! What a program outside the window may do for the user, such as Claude Code: keep strategies and have the window show a test.
//! It goes through the same checks as the window. Making a signal isn't among it.

use crate::{
    AppError, Desk,
    ports::{Connection, ToShow},
};
use signaldesk_domain::{
    DomainError,
    market::Symbol,
    rules::{self, Rules},
    session::Session,
};

/// The parts of the history that the Backtest screen can choose.
const SHOWN: [usize; 2] = [250, 750];

fn bad(why: String) -> AppError {
    DomainError::InvalidSettings(why).into()
}

impl Desk {
    /// One of the user's, or one that the app comes with.
    pub fn strategy(&self, name: &str) -> Result<Rules, AppError> {
        let own = self.settings()?.strategies;
        own.into_iter().chain(rules::presets()).find(|s| s.name == name).ok_or_else(|| bad(format!("no strategy is called {name:?}")))
    }

    /// Keeps a strategy written in code. One that has the name already is only replaced if that was asked for, and is given back.
    /// Instruments that follow it go by the new one from then on.
    pub fn keep_code(&self, name: &str, code: &str, session: Option<Session>, replace: bool) -> Result<Option<Rules>, AppError> {
        let mut settings = self.settings()?;
        let name = name.trim();
        let old = settings.strategies.iter_mut().find(|s| s.name == name);
        let session = session.or(old.as_ref().map(|s| s.session)).unwrap_or_default();
        let new = Rules { name: name.into(), session, code: Some(code.into()), ..Rules::default() };
        let before = match old {
            Some(_) if !replace => return Err(bad(format!("a strategy is called {name:?} already"))),
            Some(old) => Some(std::mem::replace(old, new)),
            None => {
                settings.strategies.push(new);
                None
            }
        };
        self.save_settings(&settings)?;
        Ok(before)
    }

    /// Has an instrument follow a strategy. None is the built-in rule. A ready-made one becomes one of the user's.
    pub fn follow(&self, symbol: &Symbol, strategy: Option<&str>) -> Result<(), AppError> {
        let mut settings = self.settings()?;
        settings.instrument(symbol)?;
        if let Some(name) = strategy {
            let rules = self.strategy(name)?;
            if !settings.strategies.iter().any(|s| s.name == name) {
                settings.strategies.push(rules);
            }
        }
        for i in settings.instruments.iter_mut().filter(|i| i.symbol == *symbol) {
            i.strategy = strategy.map(Into::into);
        }
        self.save_settings(&settings)
    }

    /// Asks the window to open a backtest. If it is closed, it does once it opens.
    pub fn ask_to_show(&self, test: &ToShow) -> Result<(), AppError> {
        let settings = test.terms.over(self.settings()?)?;
        settings.instrument(&test.symbol)?;
        if let Some(name) = &test.strategy {
            self.strategy(name)?;
        }
        if test.last.is_some_and(|n| !SHOWN.contains(&n)) {
            return Err(bad(format!("the screen shows all candles, or the last {} or {}", SHOWN[0], SHOWN[1])));
        }
        Ok(self.requests.leave(test)?)
    }

    pub fn is_asked_to_show(&self) -> bool {
        self.requests.waiting()
    }

    /// Whether Claude Code may use this app.
    pub fn claude_code(&self) -> Result<Connection, AppError> {
        Ok(self.tools.connection()?)
    }

    /// Adds this app to Claude Code's tools, or takes it out. Only the window does, when the user says so.
    pub fn connect_claude_code(&self, on: bool) -> Result<Connection, AppError> {
        if on { self.tools.connect() } else { self.tools.disconnect() }?;
        self.claude_code()
    }

    /// Gives a request once.
    pub fn asked_to_show(&self) -> Result<Option<ToShow>, AppError> {
        Ok(self.requests.take()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Terms, Tested,
        fakes::{World, coded, desk},
    };
    use signaldesk_domain::market::Timeframe;

    fn symbol(text: &str) -> Symbol {
        Symbol::new(text).unwrap()
    }

    #[test]
    fn a_strategy_is_only_replaced_when_asked_to_and_the_old_one_is_given_back() {
        let (desk, _) = desk(World::sample());
        let code = |stance: &str| coded(stance).code.unwrap();
        assert_eq!(desk.keep_code(" Mine ", &code("LONG"), Some(Session::London), false), Ok(None));
        assert!(desk.keep_code("Mine", &code("FLAT"), None, false).unwrap_err().to_string().contains("already"));
        assert_eq!(desk.strategy("Mine").unwrap().code, Some(code("LONG")));
        let old = desk.keep_code("Mine", &code("FLAT"), None, true).unwrap().unwrap();
        assert_eq!(old.code, Some(code("LONG")));
        // Its session stays unless another one was given.
        let now = desk.strategy("Mine").unwrap();
        assert_eq!((now.code, now.session), (Some(code("FLAT")), Session::London));
        assert_eq!(desk.settings().unwrap().strategies.len(), 1);
    }

    #[test]
    fn an_instrument_follows_what_there_is_and_nothing_else() {
        let (desk, _) = desk(World::sample());
        let ready_made = rules::presets().remove(0).name;
        desk.follow(&symbol("AAPL"), Some(&ready_made)).unwrap();
        let settings = desk.settings().unwrap();
        assert_eq!(settings.strategies.len(), 1);
        let follows: Vec<_> = settings.instruments.iter().filter_map(|i| i.strategy.as_deref()).collect();
        assert_eq!(follows, [ready_made.as_str()]);
        assert!(desk.follow(&symbol("AAPL"), Some("Gone")).is_err());
        assert!(desk.follow(&symbol("TSLA"), None).is_err());
        assert_eq!(desk.settings().unwrap(), settings);
        desk.follow(&symbol("AAPL"), None).unwrap();
        assert_eq!(desk.settings().unwrap().instruments[0].strategy, None);
    }

    #[test]
    fn claude_code_gets_the_app_and_loses_it_when_the_user_says_so() {
        use crate::ports::Connected;
        let (desk, _) = desk(World::sample());
        assert_eq!(desk.claude_code().unwrap().state, Connected::No);
        assert_eq!(desk.connect_claude_code(true).unwrap().state, Connected::Yes);
        assert_eq!(desk.connect_claude_code(false).unwrap().state, Connected::No);
    }

    #[test]
    fn a_test_to_show_waits_until_it_is_taken_and_changes_no_setting() {
        let (desk, _) = desk(World::sample());
        let before = desk.settings().unwrap();
        let terms = Terms { cost_bps: Some(1.0), ..Terms::default() };
        let test = ToShow { symbol: symbol("MSFT"), timeframe: Timeframe::D1, last: None, strategy: None, terms };
        for wrong in [
            ToShow { symbol: symbol("TSLA"), ..test.clone() },
            ToShow { strategy: Some("Gone".into()), ..test.clone() },
            ToShow { last: Some(100), ..test.clone() },
            ToShow { terms: Terms { cost_bps: Some(-1.0), ..terms }, ..test.clone() },
        ] {
            assert!(desk.ask_to_show(&wrong).is_err(), "{wrong:?}");
        }
        assert!(!desk.is_asked_to_show());
        desk.ask_to_show(&test).unwrap();
        assert!(desk.is_asked_to_show());
        assert_eq!(desk.asked_to_show(), Ok(Some(test)));
        assert_eq!(desk.asked_to_show(), Ok(None));
        assert_eq!(desk.settings().unwrap(), before);
        // What it shows is what a test of the same terms says.
        assert!(desk.backtest(&symbol("MSFT"), Timeframe::D1, None, Tested::BuiltIn, &terms).is_ok());
    }
}
