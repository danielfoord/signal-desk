// Gives SignalDesk the candles of this terminal. It reads prices only: it can't place an order or see the account's money.
//
// SignalDesk leaves a question in the folder that all terminals share: Common\Files\SignalDesk\ask\<name>.txt with
// "<symbol>;<minutes of a candle>;<how many>". The answer comes as answer\<name>.csv:
//   candles;<this version>;<server>;<symbol here>;<minutes that the server's clock is ahead of UTC now>
//   weeks;<when each of the last weeks opened, by the server's clock>;...
//   <time by the server's clock>;<open>;<high>;<low>;<close>;<volume>;<spread>       one line for each candle, oldest first
// or, where that can't be done:
//   error;<why>
// Times are in seconds since 1970. A spread is in the price's currency, as it was when the candle opened, and empty if that isn't known.
// While it runs, alive.txt is written again every few seconds: <this version>;<server>, and what it gives besides on the next lines.
//
// Prices as they move go into live.csv while SignalDesk shows them. It says which in watch.txt, a line of "<symbol>;<minutes of a candle>"
// for each, and leaves that again every second. live.csv begins as an answer does, and has the last three candles of each, the newest of
// which is still forming while the market is open:
//   live;<this version>;<server>;;<minutes that the server's clock is ahead of UTC now>
//   weeks;...
//   <symbol>;<minutes of a candle>;<time by the server's clock>;<open>;<high>;<low>;<close>;<volume>
#property service
#property version "1.2"
#property description "Gives SignalDesk the candles of this terminal. It places no orders."

#define VERSION 1
#define HOME "SignalDesk\\"
#define TEXT (FILE_TXT | FILE_ANSI | FILE_COMMON)

/// A name with only its letters and digits, in capitals.
string plain(const string name)
  {
   string out = "";
   for(int i = 0; i < StringLen(name); i++)
     {
      ushort c = StringGetCharacter(name, i);
      if((c >= '0' && c <= '9') || (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z'))
         out += ShortToString(c);
     }
   StringToUpper(out);
   return out;
  }

/// What this broker calls a symbol: XAU/USD can be XAUUSD, XAUUSD.r or XAUUSDm, and AAPL can be AAPL.US or #AAPL. Empty if it has none.
string symbol_for(const string wanted)
  {
   bool custom = false;
   if(SymbolExist(wanted, custom))
      return wanted;
   const string want = plain(wanted);
   const int length = StringLen(want);
   string best = "";
   for(int i = 0; i < SymbolsTotal(false); i++)
     {
      const string name = SymbolName(i, false);
      if(plain(name) == want)
         return name;
      const string bare = StringGetCharacter(name, 0) == '#' ? StringSubstr(name, 1) : name;
      string start = StringSubstr(bare, 0, length);
      StringToUpper(start);
      if(start != want)
         continue;
      // What follows has to be the broker's addition, not more of another name: AA isn't AAPL.
      const ushort next = StringGetCharacter(bare, length);
      const bool added = next == '.' || next == '_' || next == '-' || next == '#' || next == '+' || (next >= 'a' && next <= 'z');
      if(added && (best == "" || StringLen(name) < StringLen(best)))
         best = name;
     }
   return best;
  }

/// Waits, while live prices go on.
void rest(const int milliseconds)
  {
   const ulong since = GetTickCount64();
   while(!IsStopped() && GetTickCount64() - since < (ulong)milliseconds)
     {
      live();
      Sleep(50);
     }
  }

/// All candles there are, up to `count`. What the terminal hasn't got yet comes from the broker, a part at a time. After `seconds` it
/// gives what it has by then: SignalDesk keeps that and gets the rest the next time.
int load(const string symbol, const ENUM_TIMEFRAMES period, const int count, const int seconds, MqlRates &rates[])
  {
   int had = -1;
   int same = 0;
   const ulong since = GetTickCount64();
   while(!IsStopped() && GetTickCount64() - since < (ulong)seconds * 1000)
     {
      ResetLastError();
      const int got = CopyRates(symbol, period, 0, count, rates);
      if(got >= count)
         return got;
      same = got > 0 && got == had ? same + 1 : 0;
      had = got;
      if(same >= 3 && SeriesInfoInteger(symbol, period, SERIES_SYNCHRONIZED))
         return got;
      rest(250);
     }
   return had;
  }

/// A file that isn't there for the reader until `finish`.
int begin(const string file)
  {
   return FileOpen(file + ".part", FILE_WRITE | TEXT, 0, CP_UTF8);
  }

bool finish(const string file, const int handle)
  {
   FileClose(handle);
   return FileMove(file + ".part", FILE_COMMON, file, FILE_COMMON | FILE_REWRITE);
  }

int ahead()
  {
   return (int)MathRound((double)(TimeTradeServer() - TimeGMT()) / 900.0) * 15;
  }

/// When each week of the last year opened. SignalDesk tells from it when the server's clock changes for summer.
string weeks()
  {
   static string known = "";
   static datetime since = 0;
   if(known != "" && TimeGMT() - since < 86400)
      return known;
   string line = "weeks";
   const string pair = symbol_for("EUR/USD");
   MqlRates rates[];
   if(pair != "" && SymbolSelect(pair, true))
     {
      const int got = load(pair, PERIOD_H1, 7500, 15, rates);
      for(int i = 1; i < got; i++)
         if(rates[i].time - rates[i - 1].time > 86400)
            line += ";" + IntegerToString((long)rates[i].time);
     }
   if(line == "weeks")
      return line;
   known = line;
   since = TimeGMT();
   return known;
  }

ENUM_TIMEFRAMES period_of(const int minutes)
  {
   switch(minutes)
     {
      case 1:     return PERIOD_M1;
      case 5:     return PERIOD_M5;
      case 15:    return PERIOD_M15;
      case 30:    return PERIOD_M30;
      case 60:    return PERIOD_H1;
      case 240:   return PERIOD_H4;
      case 1440:  return PERIOD_D1;
      case 10080: return PERIOD_W1;
     }
   return PERIOD_CURRENT;
  }

/// The spreads found so far, so that the years aren't gone through again for every new candle.
struct Known
  {
   string            of;
   datetime          times[];
   double            spreads[];
  };
Known kept_spreads[];

int known_of(const string name)
  {
   const int size = ArraySize(kept_spreads);
   for(int i = 0; i < size; i++)
      if(kept_spreads[i].of == name)
         return i;
   ArrayResize(kept_spreads, size + 1);
   kept_spreads[size].of = name;
   return size;
  }

/// When the first candle of a minute opened that a program can see here. "Max bars in chart" in the terminal's options is the most it
/// may see. What the terminal hasn't got yet comes from the broker: that may take up to `seconds`.
datetime first_minute(const string symbol, const datetime wanted, const int seconds)
  {
   datetime times[];
   int had = 0;
   int same = 0;
   const ulong since = GetTickCount64();
   while(!IsStopped() && GetTickCount64() - since < (ulong)seconds * 1000)
     {
      CopyTime(symbol, PERIOD_M1, wanted, 1, times);
      const int bars = Bars(symbol, PERIOD_M1);
      same = bars > 0 && bars == had ? same + 1 : 0;
      had = bars;
      if(same >= 3 && SeriesInfoInteger(symbol, PERIOD_M1, SERIES_SYNCHRONIZED))
         break;
      rest(250);
     }
   return had > 0 && CopyTime(symbol, PERIOD_M1, had - 1, 1, times) == 1 ? times[0] : 0;
  }

/// What the broker adds to the spread for this kind of account. Its candles and stored ticks come without that and its quotes with it,
/// so the two are compared for the same moment. Less than 0 if that can't be told now.
double added(const string symbol)
  {
   for(int i = 0; i < 20 && !IsStopped(); i++)
     {
      MqlTick quote;
      MqlTick stored[];
      if(SymbolInfoTick(symbol, quote) && quote.ask > quote.bid && CopyTicksRange(symbol, stored, COPY_TICKS_INFO, quote.time_msc, quote.time_msc) > 0)
        {
         const int last = ArraySize(stored) - 1;
         return MathMax(0.0, (quote.ask - quote.bid) - (stored[last].ask - stored[last].bid));
        }
      rest(100);
     }
   return -1.0;
  }

/// What the spread was when each candle opened, without what the broker adds, or 0 where that can't be told. A longer candle only
/// has the lowest spread of its time, which nobody could count on, so it is taken from the candle of the first minute. Some minutes
/// have none: then that of the last one before counts.
void spreads(const string symbol, const ENUM_TIMEFRAMES period, const MqlRates &rates[], const int got, double &found[])
  {
   const double point = SymbolInfoDouble(symbol, SYMBOL_POINT);
   const int length = PeriodSeconds(period);
   ArrayResize(found, got);
   ArrayInitialize(found, 0.0);
   if(period == PERIOD_M1)
     {
      for(int i = 0; i < got; i++)
         found[i] = rates[i].spread > 0 || i == 0 ? rates[i].spread * point : found[i - 1];
      return;
     }
   const int own = known_of(symbol + ";" + IntegerToString(length));
   const int before = ArraySize(kept_spreads[own].times);
   for(int i = 0, k = 0; i < got; i++)
     {
      while(k < before && kept_spreads[own].times[k] < rates[i].time)
         k++;
      if(k < before && kept_spreads[own].times[k] == rates[i].time)
         found[i] = kept_spreads[own].spreads[k];
     }
   datetime first = before == 0 ? first_minute(symbol, rates[0].time, 40) : 0;
   bool waited = before == 0;
   MqlRates minutes[];
   ArraySetAsSeries(minutes, false);
   // A month at a time: all minutes of ten years at once would take hundreds of megabytes.
   for(int last = got - 1; last >= 0 && !IsStopped();)
     {
      live();
      if(found[last] > 0.0)
        {
         last--;
         continue;
        }
      int from = last;
      while(from > 0 && rates[last].time - rates[from - 1].time < 30 * 86400)
         from--;
      const datetime begins = MathMax(rates[from].time, first);
      const datetime ends = rates[last].time + length - 1;
      const int count = begins < ends ? CopyRates(symbol, PERIOD_M1, begins, ends, minutes) : 0;
      if(count < 1)
        {
         if(waited)
            break;
         first = first_minute(symbol, rates[0].time, 40);
         waited = true;
         continue;
        }
      for(int m = 1; m < count; m++)
         if(minutes[m].spread == 0)
            minutes[m].spread = minutes[m - 1].spread;
      for(int i = from, m = 0; i <= last; i++)
        {
         while(m < count && minutes[m].time < rates[i].time)
            m++;
         if(m < count && minutes[m].time < rates[i].time + length)
            found[i] = minutes[m].spread * point;
        }
      last = from - 1;
     }
   // Those from before the first of these stay: only the latest candles may have been asked for.
   int kept = 0;
   while(kept < before && kept_spreads[own].times[kept] < rates[0].time)
      kept++;
   ArrayResize(kept_spreads[own].times, kept + got);
   ArrayResize(kept_spreads[own].spreads, kept + got);
   for(int i = 0; i < got; i++)
      if(found[i] > 0.0)
        {
         kept_spreads[own].times[kept] = rates[i].time;
         kept_spreads[own].spreads[kept++] = found[i];
        }
   ArrayResize(kept_spreads[own].times, kept);
   ArrayResize(kept_spreads[own].spreads, kept);
  }

/// Whether to go by traded volume: where the broker gives it, else by the number of price changes, as the exported indicators do.
/// Some give it for a few candles in thousands. It would be 0 for all others.
bool traded(const MqlRates &rates[], const int got)
  {
   int with = 0;
   for(int i = 0; i < got; i++)
      if(rates[i].real_volume > 0)
         with++;
   return with * 2 > got;
  }

/// A candle as SignalDesk reads it, without its spread.
string line(const MqlRates &rate, const int digits, const bool by_trades)
  {
   return IntegerToString((long)rate.time) + ";" + DoubleToString(rate.open, digits) + ";" + DoubleToString(rate.high, digits) + ";"
          + DoubleToString(rate.low, digits) + ";" + DoubleToString(rate.close, digits) + ";"
          + IntegerToString(by_trades ? rate.real_volume : rate.tick_volume);
  }

/// Writes the candles. Gives what went wrong, if anything did: then nothing was written.
string answer(const string question, const int file)
  {
   string parts[];
   if(StringSplit(question, ';', parts) != 3)
      return "error;the question can't be read";
   const ENUM_TIMEFRAMES period = period_of((int)StringToInteger(parts[1]));
   const int count = (int)MathMin(StringToInteger(parts[2]), 1000000);
   if(period == PERIOD_CURRENT || count < 1)
      return "error;the question can't be read";
   if(!TerminalInfoInteger(TERMINAL_CONNECTED))
      return "error;it isn't connected to your broker";
   const string symbol = symbol_for(parts[0]);
   if(symbol == "")
      return "error;your broker has no " + parts[0] + ". Give the instrument the name that your broker uses";
   if(!SymbolSelect(symbol, true))
      return "error;it can't add " + symbol + " to its Market Watch";
   MqlRates rates[];
   ArraySetAsSeries(rates, false);
   const int got = load(symbol, period, count, 60, rates);
   if(got < 1)
      return "error;it got no candles of " + symbol + " (error " + IntegerToString(GetLastError()) + ")";
   const bool by_trades = traded(rates, got);
   const int digits = (int)SymbolInfoInteger(symbol, SYMBOL_DIGITS);
   double spread[];
   spreads(symbol, period, rates, got, spread);
   const double more = added(symbol);
   FileWriteString(file, "candles;" + IntegerToString(VERSION) + ";" + AccountInfoString(ACCOUNT_SERVER) + ";" + symbol + ";" + IntegerToString(ahead()) + "\n");
   FileWriteString(file, weeks() + "\n");
   // A line at a time: putting one text of them all together takes most of a minute.
   for(int i = 0; i < got; i++)
      FileWriteString(file, line(rates[i], digits, by_trades) + ";" + (spread[i] > 0.0 && more >= 0.0 ? DoubleToString(spread[i] + more, digits) : "") + "\n");
   return "";
  }

/// What SignalDesk shows now: the symbol, what this broker calls it, and the length of a candle.
struct Watched
  {
   string            asked;
   string            symbol;
   ENUM_TIMEFRAMES   period;
  };
Watched watched[];

/// Takes what SignalDesk left. Gives whether it still shows prices: it leaves that again every second.
bool watching()
  {
   static string known = "";
   static ulong since = 0;
   const string file = HOME + "watch.txt";
   if(FileIsExist(file, FILE_COMMON))
     {
      const int handle = FileOpen(file, FILE_READ | FILE_SHARE_READ | TEXT, 0, CP_UTF8);
      string text = "";
      while(handle != INVALID_HANDLE && !FileIsEnding(handle))
         text += FileReadString(handle) + "\n";
      if(handle != INVALID_HANDLE)
         FileClose(handle);
      FileDelete(file, FILE_COMMON);
      if(text != "")
         since = GetTickCount64();
      if(text != "" && text != known)
        {
         known = text;
         ArrayResize(watched, 0);
         string lines[];
         for(int i = 0, all = StringSplit(text, '\n', lines); i < all; i++)
           {
            string parts[];
            if(StringSplit(lines[i], ';', parts) != 2)
               continue;
            Watched one;
            one.asked = lines[i];
            one.symbol = symbol_for(parts[0]);
            one.period = period_of((int)StringToInteger(parts[1]));
            if(one.symbol == "" || one.period == PERIOD_CURRENT || !SymbolSelect(one.symbol, true))
               continue;
            const int size = ArraySize(watched);
            ArrayResize(watched, size + 1);
            watched[size] = one;
           }
        }
     }
   return since > 0 && GetTickCount64() - since < 5000;
  }

/// Writes the prices that SignalDesk shows, if any moved, and else once a second to say that they still come.
void live()
  {
   static bool busy = false;
   static ulong looked = 0;
   static ulong written = 0;
   static ulong told = 0;
   static string clock = "";
   static string last = "";
   // It comes by here again while it waits for candles.
   if(busy || GetTickCount64() - looked < 100)
      return;
   busy = true;
   looked = GetTickCount64();
   if(watching() && TerminalInfoInteger(TERMINAL_CONNECTED))
     {
      if(clock == "" || looked - told > 60000)
        {
         clock = weeks();
         told = GetTickCount64();
        }
      string text = "live;" + IntegerToString(VERSION) + ";" + AccountInfoString(ACCOUNT_SERVER) + ";;" + IntegerToString(ahead()) + "\n" + clock + "\n";
      for(int i = 0; i < ArraySize(watched); i++)
        {
         MqlRates latest[];
         ArraySetAsSeries(latest, false);
         const int got = CopyRates(watched[i].symbol, watched[i].period, 0, 3, latest);
         const int digits = (int)SymbolInfoInteger(watched[i].symbol, SYMBOL_DIGITS);
         for(int k = 0; k < got; k++)
            text += watched[i].asked + ";" + line(latest[k], digits, traded(latest, got)) + "\n";
        }
      if(text != last || GetTickCount64() - written > 1000)
        {
         const int handle = begin(HOME + "live.csv");
         if(handle != INVALID_HANDLE)
            FileWriteString(handle, text);
         if(handle != INVALID_HANDLE && finish(HOME + "live.csv", handle))
           {
            last = text;
            written = GetTickCount64();
           }
        }
     }
   busy = false;
  }

bool alive()
  {
   const string file = HOME + "alive.txt";
   const int handle = begin(file);
   if(handle == INVALID_HANDLE)
      return false;
   FileWriteString(handle, IntegerToString(VERSION) + ";" + AccountInfoString(ACCOUNT_SERVER) + "\nspreads\nlive");
   return finish(file, handle);
  }

void OnStart()
  {
   FolderCreate(HOME + "ask", FILE_COMMON);
   FolderCreate(HOME + "answer", FILE_COMMON);
   // Held for as long as it runs: with two terminals, SignalDesk would get its candles now from one broker and now from another.
   const int lock = FileOpen(HOME + "lock", FILE_WRITE | FILE_BIN | FILE_COMMON);
   if(lock == INVALID_HANDLE)
     {
      Print("Another MetaTrader gives SignalDesk its candles already. Stop SignalDesk there first, under Services.");
      return;
     }
   FolderClean(HOME + "ask", FILE_COMMON);
   FolderClean(HOME + "answer", FILE_COMMON);
   Print("SignalDesk gets its candles from here.");
   ulong last = 0;
   while(!IsStopped())
     {
      if(last == 0 || GetTickCount64() - last > 3000)
        {
         alive();
         last = GetTickCount64();
        }
      string name;
      const long search = FileFindFirst(HOME + "ask\\*.txt", name, FILE_COMMON);
      if(search != INVALID_HANDLE)
        {
         FileFindClose(search);
         const string ask = HOME + "ask\\" + name;
         const int handle = FileOpen(ask, FILE_READ | FILE_SHARE_READ | TEXT, 0, CP_UTF8);
         const string question = handle == INVALID_HANDLE ? "" : FileReadString(handle);
         if(handle != INVALID_HANDLE)
            FileClose(handle);
         FileDelete(ask, FILE_COMMON);
         const string file = HOME + "answer\\" + StringSubstr(name, 0, StringLen(name) - 4) + ".csv";
         const int out = begin(file);
         if(out != INVALID_HANDLE)
            FileWriteString(out, answer(question, out));
         if(out == INVALID_HANDLE || !finish(file, out))
            Print("The answer can't be written: error ", GetLastError());
         last = 0;
         continue;
        }
      rest(100);
     }
   FileDelete(HOME + "alive.txt", FILE_COMMON);
   FileDelete(HOME + "live.csv", FILE_COMMON);
   FileClose(lock);
  }
