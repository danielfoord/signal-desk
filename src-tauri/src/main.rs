// No console window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `SignalDesk mcp` is for Claude Code: it answers on standard input and output, without a window.
    if std::env::args().nth(1).as_deref() == Some("mcp") { signal_desk_lib::serve() } else { signal_desk_lib::run() }
}
