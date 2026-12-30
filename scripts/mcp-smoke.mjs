// Talks to a built app as Claude Code does, and fails unless it answers with its tools.
//   node scripts/mcp-smoke.mjs <program>
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";

const data = mkdtempSync(join(tmpdir(), "signal-desk-mcp-"));
writeFileSync(join(data, "settings.toml"), "sample_data = true\n");
const app = spawn(process.argv[2], ["mcp"], { env: { ...process.env, SIGNAL_DESK_DATA: data }, stdio: ["pipe", "pipe", "inherit"] });
const fail = (why) => {
  console.error(`error: ${why}`);
  app.kill();
  process.exit(1);
};
const late = setTimeout(() => fail("no answer within a minute"), 60_000);
let done = false;
app.on("error", (e) => fail(e.message));
app.on("exit", (code) => (done ? process.exit(code ?? 1) : fail(`it ended early (${code})`)));
// It may be gone already, which is said above.
app.stdin.on("error", () => {});

const waiting = new Map();
createInterface({ input: app.stdout }).on("line", (line) => {
  let message;
  try {
    message = JSON.parse(line);
  } catch {
    fail(`this isn't the protocol: ${line}`);
  }
  waiting.get(message.id)?.(message.result ?? fail(JSON.stringify(message.error)));
});
const send = (message) => app.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
let id = 0;
const ask = (method, params = {}) => new Promise((done) => (waiting.set(++id, done), send({ id, method, params })));

await ask("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "smoke", version: "1" } });
send({ method: "notifications/initialized" });
const { tools } = await ask("tools/list");
const answer = await ask("tools/call", { name: "backtest", arguments: { symbol: "AAPL", timeframe: "1day", strategy: "built-in" } });
const { stats } = JSON.parse(answer.content[0].text);
if (!stats?.bars) fail("a backtest without figures");
console.log(`${tools.length} tools, a backtest of ${stats.bars} bars`);
clearTimeout(late);
done = true;
app.stdin.end();
