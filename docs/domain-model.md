# Domain model

SignalDesk watches instruments and says when to buy or sell. **It never places an order.** Code does the maths;
Claude gives its judgement and can only hold a new position back.

## Words

| Word | Meaning |
|---|---|
| Instrument | A symbol, its class (stock, forex, commodity), what trading it costs and whether it may go short. Until the user says, stocks may not and the rest may. |
| Candle | Open, high, low, close and volume of one bar, by its UTC opening time. |
| Spread | How far the price to buy at was above the price to sell at when a candle opened, with what the broker adds for the user's account. Candles have the price to sell at. |
| Commission | What the broker takes for each lot of an order, on top of the spread. |
| Timeframe | How long a bar lasts: 1m, 5m, 15m, 30m, 1h, 4h, 1D, 1W. |
| Series | Candles in time order, each time once. Only closed ones reach the rule, and none of a weekend. |
| Service | The small program that the app adds to the user's MetaTrader 5. It gives the app the broker's candles and live prices, and can't place an order. |
| Live price | The price as it moves, with the candle that is still forming. It is there to look at: no strategy, signal or backtest sees it. |
| Catching up | Getting the candles that closed since the last stored one, for the chart that is looked at. It makes no journalled signal. |
| Stored candles | All that were fetched so far, by instrument and timeframe. Fetching adds to them and never takes any away. |
| Split | A share that became several, or several that became one. All its prices before change alike. |
| Weekend | From Friday to Sunday at 17:00 in New York, when forex and commodities don't trade. Some sources quote them then all the same. |
| Strategy | What decides the stance: the built-in rule, or conditions or code of the user's own. Each instrument follows one. |
| Code | A strategy as a script that gives the stance at each close. Every strategy can be written out as one that decides the same. |
| Fault | What is wrong with code, and on which line. A strategy with one makes no signal. |
| Condition | A comparison of two prices or indicators at a candle's close. |
| Session | A stock exchange's day by its published calendar: New York's, 09:30 to 16:00 or 13:00, or London's, 08:00 to 16:30 or 12:30. |
| Day before | The last whole day of trading. A day ends at 17:00 in New York, for every instrument. |
| Anchored VWAP | The average price, weighed by volume, since the lowest low or highest high of so many candles. Without volume each candle counts the same. |
| Order block | The last opposite candle before a close beyond the candles before it. It counts from the next candle until a close through it. |
| VWAP pullback | A strategy that buys dips to the day's VWAP in an uptrend, or the mirror of it. It has settings instead of conditions. |
| Draft | A strategy Claude wrote from the user's words. Nothing follows it until the user saves it and says so. |
| Stance | Long, flat or short. Short only where the instrument may go short. |
| Action | What to do to move between stances: buy, sell or hold. |
| Exit | A buy or sell that closes a position and opens none. The screens and messages call it EXIT, never BUY or SELL. |
| Signal | The rule's answer for one closed bar, with Claude's review if it was asked. |
| Review | Claude agrees or disagrees, with confidence, risks and what would prove it wrong. |
| Veto | A review that disagrees with opening a position. Nothing is opened. |
| Blackout | The time around scheduled news when no new position is opened. |
| Sentiment | Claude's reading of public news about an instrument, with links. |
| Stop | The price at which a position is wrong. The strategy names it when the position opens, and closes the position itself. |
| Stop loss | A stop that the broker holds too, where the strategy says so. It gets out at that price in the middle of a candle, whether the app runs or not. |
| Default stop | The stop of a position whose strategy gives it none: 5% from the close that decides it, until the user says otherwise. The app closes the position at the first close at or past it, and opens none until the strategy wants something else. 0 is none. |
| Risk | What a position loses at its stop, in percent of the account. A price that jumps past the stop loses more. |
| Size | How much of the account a position may use: the risk divided by the distance to the stop, up to the largest position. |
| Limit | What keeps a position from being larger: its risk, the largest position, the risk of all positions, or the account with its leverage. The smallest counts, so raising one can change nothing. One that does nothing says so on the screen, with what it would take. |
| Room | What the open positions leave for a new one: of the total risk, and of the account. |
| Leverage | How many times the account all positions together may be worth. 1 borrows nothing, and is what it is until the user changes it. |
| Margin | The account's own money that a broker asks for with a position: a thirtieth of what it is worth for major currencies, a twentieth for other currencies and gold, a tenth for other commodities, a fifth for shares. |
| Close-out | The broker closes every position once the account is down to half the margin they need. |
| Lot | What forex and commodities are traded in: 100,000 units of a currency, 100 ounces of gold, 5,000 of silver, 1,000 barrels of oil. For any other commodity the user has to say. Shares have none. |
| Smallest lot | What a position is a multiple of: 0.01 until the user says otherwise. 0 is any size. |
| Rate | How much of the currency of a price £1 was, by the last daily close before. Only lots go by it. |
| Funds | The money a backtest is made with: what the account starts with, and what is paid in each month. |
| First £1 | What £1 that was in the account from the start became. What is paid in later is no gain, so this isn't the profit on all that was paid in. |
| Terms | What one backtest takes in place of the settings: sizes, funds, costs, whether shorts are allowed, the smallest lot, how many funds the rotation holds, or the built-in rule's numbers. It changes no signal until the user saves it. |
| Request | A backtest that a program outside the window asks it to show. It waits until the window takes it, and changes no setting. |
| Journal | Every signal made going forward. It is only added to. |
| Scorecard | How journalled signals did, split by whether Claude agreed. |
| Rotation | A few funds ranked once a month, of which the best are held in equal shares until the next. It is off until the user turns it on. |
| Momentum | What the rotation ranks by: the mean of a fund's returns over 63, 126 and 252 candles, about 3, 6 and 12 months. |
| Share | An equal part of the money. That of a fund that has fallen, or is under its 200-day average, stays in cash. |
| Record | What the rotation said for each month, written down at the time. It is only added to. |
| Drawing | A level, line, zone or marker that Claude puts on the chart. |

## Rules

1. A strategy makes every signal. The built-in one is a fast and slow moving average with an RSI filter. Claude can
   draft a strategy, but can't create a signal.
2. Claude and the news calendar can hold back a new position. Neither can block an exit.
3. A candle that is still forming is never used.
4. Backtests fill at the next bar's open and include costs. They leave out Claude and past blackouts.
   Their figures are those of the whole account, with every position sized by its stop. If any had no stop, because the default stop is 0, there are none.
   Gains stay in the account, so they compound. What is paid in is no gain, and waits in cash for the next position. Buying
   and holding gets the same payments on the same days. What exchange rates did to gains is left out.
   Each order pays the spread of the candle it fills in: all of it when it buys, nothing when it sells. An order whose spread
   isn't known pays the usual cost, and the screen says how many did. A cost that the user tries counts for every order
   instead. The commission comes on top of each of these.
   A stop loss is the one order inside a candle: it fills at its price, or at the open of a candle that opens past it.
5. The scorecard judges only journalled signals. Nothing is backfilled.
6. Sample data is never journalled.
7. Code sees closed candles up to the one it decides, and nothing else: no files, no network, no clock. See
   `strategy-code.md`.
8. If the calendar can't be read and the news guard is on, new positions wait.

9. The rotation decides a month by the candles before it, and fills at its first open. Its backtest and what it says for
   this month come from the same code. It never goes short, and Claude and the news have no say in it.
   The Backtest screen runs it with money too, month by month. It can also try one strategy on all of its funds, which is
   another test: its picks have no part in that.
10. A month goes on record once every fund has its candles, and stays as it was said. A month that began before the
    rotation was turned on counts from the next open.
11. A position is sized so that its stop costs at most the risk of one trade, 1% of the account until the user says otherwise.
    It is never larger than the largest position, 20%. Without a stop it has no size.
    Signals, charts and backtests all use the default stop alike.
12. All open positions together risk at most the total, 5%, and are never worth more than the account times its leverage. That is
    1, which borrows nothing, until the user says otherwise, and never more than a UK broker may lend a private customer on the
    instrument. A new one gets what is left, in the order of the watchlist. This holds for signals and for a backtest of several instruments in one account. One of
    a single instrument has the account to itself.
13. A signal comes once, when the stance changes. One that found no room isn't offered again when room frees up, and a backtest
    of several instruments misses it too. An instrument that opens a position without a stop is left out of that backtest.
14. With leverage a backtest watches the margin inside each candle, as if every position reached its worst price at the same
    time. After a close-out an instrument waits for its next signal. The account never goes below nothing. Interest is the
    overnight cost, paid on all of a position, and the screen says so where it is 0.
15. A backtest rounds each position in forex or a commodity down to whole lots, after every limit on its size. One that comes to
    less than the smallest lot isn't opened, isn't offered again, and is counted, with what the smallest lot would have taken.
    Without a rate the instrument can't be tested, unless its smallest lot is 0. Signals and the figures beside a chart are in
    percent of the account and know nothing of lots.

16. Another program, such as Claude Code once the user has added the app to it, may keep strategies, say what follows them and change the sizes, funds and costs, through the same checks as
    the window. It makes no signal, sees no key and downloads nothing: it tests on the candles that are there. An open window shows
    what was changed within a second or two. What the user has typed there and not saved stays, but what is saved from the
    window is only what the user changed, never the rest of an old copy.
14. Stored candles are never lost: not by fetching, not by a fetch that fails, not by an update of the app. Of two candles at
    the same time the newer one counts. Where they show that a share was split since, the older prices and volumes are brought to
    the new ones. Those that a version before MetaTrader stored are read until MetaTrader's are there, which then get what the old
    ones have from before their first. Only candles that open at the same times are joined, and the old files are left alone.
    The one exception is a broker's history that turns out to be wrong: that goes when candles are fetched again.

## Layers

`domain` holds the above and does no input or output. `application` holds the use cases and the ports they need.
`infrastructure` implements the ports (files, MetaTrader, Claude, Claude Code, the script engine, Forex Factory's calendar, the keychain).
`src-tauri/src`, `cli` and `mcp` only call the application. In the interface, only `src/lib/tauri.ts` knows of Tauri.
Tests in both languages fail if a layer reaches the wrong way.

## MetaTrader

Candles come from the user's own MetaTrader 5, without a key: `mql5/Services/SignalDesk.mq5` answers the app's questions through
files in the folder that every MetaTrader on the computer shares. While the Terminal screen shows prices, the app says which every second,
and the service writes them to one more file there, up to ten times a second. The broker's times are turned into UTC. Where a broker has no
short candles that far back and MetaTrader gives longer ones, those are left out. Volume is what was traded where the broker says so
for most candles, and else how often the price changed.

Some brokers put their old history together wrongly: with the candle of the whole day among the hours, or by Europe's clock before
they went by New York's, which is an hour off in the weeks when only one of the two has changed. The history then begins after the
last week that shows it. Nothing is repaired: a shorter history that is right is better than a longer one that isn't.

A strategy can be exported as an MQL5 indicator with arrows and alerts. It places no trades. Its rules run in code that is
translated from `domain/src/portable`, which the backtest runs too, so neither can be changed without the other.
Strategies written in code can't be exported yet, and the default stop isn't in the file: a strategy without a stop says so there.

## TradingView

Any strategy, code included, can be exported as a Pine Script strategy for TradingView's strategy tester. It places simulated
orders there and no real ones. Claude converts what decides the position. Everything else is fixed, in `strategy.pine`: orders fill
at the next open, positions are sized by their stops, the default stop included, and averages start as they do here. What Claude wrote is refused if it orders, alerts, reads other data or
changes what is fixed, but only TradingView can tell whether it compiles, and only the user whether it trades the same.
