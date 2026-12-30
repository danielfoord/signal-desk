//! Claude Code's list of the tools it may use, changed through its own `claude` command. Its files are its own business.

use crate::program::quiet;
use signaldesk_application::{
    PortError,
    ports::{Connected, Connection, Tools},
};
use std::{
    env,
    path::{Path, PathBuf},
    process::Stdio,
};

/// What it knows this app by.
const NAME: &str = "signaldesk";
const NONE: &str = "No MCP server named";

pub struct ClaudeCode {
    /// Where the command may be, the likeliest first.
    folders: Vec<PathBuf>,
    /// This app, as Claude Code is to start it.
    app: PathBuf,
    /// The folder of the app's files, if it isn't the usual one.
    data: Option<String>,
}

fn problem(what: impl std::fmt::Display) -> PortError {
    PortError(format!("Claude Code: {what}"))
}

/// An app that was started from the desktop doesn't get the PATH of a terminal, so the places of the usual installers are added.
fn folders() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = env::var_os("PATH").map(|path| env::split_paths(&path).collect()).unwrap_or_default();
    if let Some(home) = env::home_dir() {
        all.extend([".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", ".volta/bin"].map(|folder| home.join(folder)));
    }
    if cfg!(windows) {
        let places = [("APPDATA", "npm"), ("LOCALAPPDATA", "Microsoft\\WinGet\\Links")];
        all.extend(places.iter().filter_map(|(base, folder)| Some(PathBuf::from(env::var_os(base)?).join(folder))));
    } else {
        all.extend(["/opt/homebrew/bin", "/usr/local/bin", "/home/linuxbrew/.linuxbrew/bin"].map(PathBuf::from));
    }
    all
}

/// As one would type it.
fn quoted(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/\\:._-=".contains(c);
    match (text.chars().all(plain), cfg!(windows)) {
        (true, _) => text.into(),
        (false, true) => format!("\"{text}\""),
        (false, false) => format!("'{}'", text.replace('\'', "'\\''")),
    }
}

impl ClaudeCode {
    pub fn system() -> Self {
        // An AppImage runs from a folder that is gone once it closes. The file itself stays.
        let app = env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| env::current_exe().ok()).unwrap_or_default();
        Self { folders: folders(), app, data: env::var("SIGNAL_DESK_DATA").ok() }
    }

    fn command(&self) -> Option<PathBuf> {
        let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
        self.folders.iter().flat_map(|folder| names.iter().map(|name| folder.join(name))).find(|file| file.is_file())
    }

    /// Its output, or what it complained of.
    fn run(&self, claude: &Path, arguments: &[String]) -> Result<Result<String, String>, PortError> {
        let mut command = quiet(claude);
        // One that npm installed needs the `node` beside it.
        let beside = claude.parent().map(Path::to_path_buf);
        let path = env::var_os("PATH").unwrap_or_default();
        if let Ok(path) = env::join_paths(beside.into_iter().chain(env::split_paths(&path))) {
            command.env("PATH", path);
        }
        // Not in a project's folder, which may have tools of its own by this name.
        if let Some(home) = env::home_dir() {
            command.current_dir(home);
        }
        let output = command.args(arguments).stdin(Stdio::null()).output().map_err(problem)?;
        let text = [output.stdout, output.stderr].map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string()).join("\n");
        Ok(if output.status.success() { Ok(text) } else { Err(text.trim().into()) })
    }

    fn adding(&self) -> Vec<String> {
        let mut all = ["mcp", "add", "--scope", "user", NAME].map(String::from).to_vec();
        if let Some(data) = &self.data {
            all.extend(["--env".into(), format!("SIGNAL_DESK_DATA={data}")]);
        }
        all.extend(["--".into(), self.app.display().to_string(), "mcp".into()]);
        all
    }

    fn found(&self) -> Result<PathBuf, PortError> {
        self.command().ok_or_else(|| problem("it wasn't found on this computer"))
    }

    fn remove(&self, claude: &Path) -> Result<(), PortError> {
        match self.run(claude, &["mcp", "remove", "--scope", "user", NAME].map(String::from))? {
            Err(why) if !why.contains(NONE) => Err(problem(why)),
            _ => Ok(()),
        }
    }
}

impl Tools for ClaudeCode {
    fn connection(&self) -> Result<Connection, PortError> {
        let command = std::iter::once("claude".into()).chain(self.adding().iter().map(|a| quoted(a))).collect::<Vec<String>>().join(" ");
        let Some(claude) = self.command() else { return Ok(Connection { state: Connected::NotFound, command }) };
        let state = match self.run(&claude, &["mcp", "get", NAME].map(String::from))? {
            // One that starts the app from where it no longer is counts as none.
            Ok(known) if known.lines().any(|line| line.trim().ends_with(&format!("Command: {}", self.app.display()))) => Connected::Yes,
            Ok(_) => Connected::No,
            Err(why) if why.contains(NONE) => Connected::No,
            Err(why) => return Err(problem(why)),
        };
        Ok(Connection { state, command })
    }

    fn connect(&self) -> Result<(), PortError> {
        let claude = self.found()?;
        // macOS runs an app that was never moved out of its download from a made-up place, a new one each time.
        if self.app.components().any(|part| part.as_os_str() == "AppTranslocation") {
            return Err(problem("move SignalDesk to your Applications folder first, and open it from there"));
        }
        if !self.app.is_file() {
            return Err(problem("SignalDesk was moved or updated since it started: restart it first"));
        }
        // It refuses a name that it has already.
        self.remove(&claude)?;
        self.run(&claude, &self.adding())?.map(drop).map_err(problem)
    }

    fn disconnect(&self) -> Result<(), PortError> {
        self.remove(&self.found()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch;
    use std::fs;

    fn code(folder: &Path) -> ClaudeCode {
        ClaudeCode { folders: vec![folder.join("none"), folder.into()], app: folder.join("Signal Desk"), data: None }
    }

    #[test]
    fn without_claude_code_it_says_what_to_type() {
        let folder = scratch("claude-code-none");
        let code = code(&folder);
        let Connection { state, command } = code.connection().unwrap();
        assert_eq!(state, Connected::NotFound);
        assert!(command.starts_with("claude mcp add --scope user signaldesk -- "), "{command}");
        assert!(command.ends_with(if cfg!(windows) { "Signal Desk\" mcp" } else { "Signal Desk' mcp" }), "{command}");
        assert!(code.connect().unwrap_err().0.contains("wasn't found"));
        assert_eq!(quoted("/Applications/SignalDesk.app"), "/Applications/SignalDesk.app");
    }

    /// Stands in for `claude`: it keeps what it was told in a file, and answers in its words.
    #[cfg(unix)]
    #[test]
    fn it_is_added_once_and_removed() {
        use std::os::unix::fs::PermissionsExt;
        let folder = scratch("claude-code");
        fs::create_dir_all(&folder).unwrap();
        let list = folder.join("list");
        let script = format!(
            r#"#!/bin/sh
list='{}'
case "$2" in
  get) [ -f "$list" ] || {{ echo 'No MCP server named "signaldesk". Run `claude mcp add` to add one.' >&2; exit 1; }}
       printf 'signaldesk:\n  Type: stdio\n  Command: %s\n  Args: mcp\n' "$(cat "$list")" ;;
  add) [ -f "$list" ] && {{ echo 'MCP server signaldesk already exists in user config' >&2; exit 1; }}
       while [ "$1" != "--" ]; do shift; done; [ "$3" = mcp ] && printf '%s' "$2" > "$list" ;;
  remove) [ -f "$list" ] || {{ echo 'No MCP server named "signaldesk" in user scope' >&2; exit 1; }}; rm "$list" ;;
esac
"#,
            list.display()
        );
        // Written aside and moved in: running a file that is still open for writing fails on Linux.
        fs::write(folder.join("next"), script).unwrap();
        fs::set_permissions(folder.join("next"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::rename(folder.join("next"), folder.join("claude")).unwrap();
        let code = code(&folder);
        let state = || code.connection().unwrap().state;
        assert_eq!(state(), Connected::No);
        assert!(code.connect().unwrap_err().0.contains("restart it"));
        fs::write(&code.app, "").unwrap();
        code.connect().unwrap();
        assert_eq!(state(), Connected::Yes);
        code.connect().unwrap();
        assert_eq!(state(), Connected::Yes);
        // The app was moved since.
        fs::write(&list, "/elsewhere/SignalDesk").unwrap();
        assert_eq!(state(), Connected::No);
        code.connect().unwrap();
        assert_eq!(state(), Connected::Yes);
        code.disconnect().unwrap();
        code.disconnect().unwrap();
        assert_eq!(state(), Connected::No);
    }

    #[test]
    fn an_app_that_was_never_moved_to_its_place_is_not_added() {
        let folder = scratch("claude-code-moved");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(if cfg!(windows) { "claude.exe" } else { "claude" }), "").unwrap();
        let code = ClaudeCode {
            app: "/private/var/folders/x/AppTranslocation/1/d/SignalDesk.app/Contents/MacOS/SignalDesk".into(),
            ..code(&folder)
        };
        assert!(code.connect().unwrap_err().0.contains("Applications folder"));
    }
}
