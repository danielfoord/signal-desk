//! Other programs that the app runs.

use std::{path::Path, process::Command};

/// Without the console window that Windows opens for each.
pub fn quiet(program: &Path) -> Command {
    #[cfg_attr(not(windows), expect(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    command
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_the_app_runs_shows_no_window() {
        let ask = r#"Add-Type -Namespace Win -Name Api -MemberDefinition '[DllImport("kernel32.dll")] public static extern IntPtr GetConsoleWindow(); [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);'; [Win.Api]::IsWindowVisible([Win.Api]::GetConsoleWindow())"#;
        let out = quiet(Path::new("powershell.exe")).args(["-NoProfile", "-Command", ask]).output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert_eq!(said.trim(), "False", "{}", String::from_utf8_lossy(&out.stderr));
    }
}
