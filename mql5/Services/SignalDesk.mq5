// Gives SignalDesk the candles of this terminal. It reads prices only: it can't place an order or see the account's money.
//
// SignalDesk leaves a question in the folder that all terminals share: Common\Files\SignalDesk\ask\<name>.txt with
// "<symbol>;<minutes of a candle>;<how many>". The answer comes as answer\<name>.csv:
//   candles;<this version>;<server>;<symbol here>;<minutes that the server's clock is ahead of UTC now>
//   weeks;<when each of the last weeks opened, by the server's clock>;...
//   <time by the server's clock>;<open>;<high>;<low>;<close>;<volume>       one line for each candle, oldest first
// or, where that can't be done:
//   error;<why>
// Times are in seconds since 1970. While it runs, alive.txt is written again every few seconds.
#property service
#property version "1.0"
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
      Sleep(250);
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
   // Traded volume where the broker gives it, else the number of price changes, as the exported indicators do.
   bool traded = false;
   for(int i = 0; i < got && !traded; i++)
      traded = rates[i].real_volume > 0;
   const int digits = (int)SymbolInfoInteger(symbol, SYMBOL_DIGITS);
   FileWriteString(file, "candles;" + IntegerToString(VERSION) + ";" + AccountInfoString(ACCOUNT_SERVER) + ";" + symbol + ";" + IntegerToString(ahead()) + "\n");
   FileWriteString(file, weeks() + "\n");
   // A line at a time: putting one text of them all together takes most of a minute.
   for(int i = 0; i < got; i++)
      FileWriteString(file, IntegerToString((long)rates[i].time) + ";" + DoubleToString(rates[i].open, digits) + ";" + DoubleToString(rates[i].high, digits) + ";"
                      + DoubleToString(rates[i].low, digits) + ";" + DoubleToString(rates[i].close, digits) + ";"
                      + IntegerToString(traded ? rates[i].real_volume : rates[i].tick_volume) + "\n");
   return "";
  }

bool alive()
  {
   const string file = HOME + "alive.txt";
   const int handle = begin(file);
   if(handle == INVALID_HANDLE)
      return false;
   FileWriteString(handle, IntegerToString(VERSION) + ";" + AccountInfoString(ACCOUNT_SERVER));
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
      Sleep(100);
     }
   FileDelete(HOME + "alive.txt", FILE_COMMON);
   FileClose(lock);
  }
