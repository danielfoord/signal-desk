//! The files that strategies are exported to.

use crate::{mql5, pine};
use signaldesk_application::{PortError, ports::Exporter};
use signaldesk_domain::{rules::Rules, sizing::Sizing};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::PathBuf,
};

pub struct Exports {
    folder: PathBuf,
}

impl Exports {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// Never writes over a file that is there: the user may have changed it.
    fn write(&self, rules: &Rules, kind: &str, text: &str) -> Result<PathBuf, PortError> {
        let name: String = rules.name.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
        let failed = |e: std::io::Error| PortError(format!("can't write to {}: {e}", self.folder.display()));
        fs::create_dir_all(&self.folder).map_err(failed)?;
        for n in 1..1000 {
            let path = self.folder.join(if n == 1 { format!("{name}.{kind}") } else { format!("{name}_{n}.{kind}") });
            match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut file) => {
                    file.write_all(text.as_bytes()).map_err(failed)?;
                    return Ok(path);
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(failed(e)),
            }
        }
        Err(PortError(format!("{} is full of exports of {}", self.folder.display(), rules.name)))
    }
}

impl Exporter for Exports {
    fn mql5(&self, rules: &Rules) -> Result<PathBuf, PortError> {
        self.write(rules, "mq5", &mql5::indicator(rules))
    }

    fn check_pine(&self, decision: &str) -> Result<(), String> {
        pine::check(decision)
    }

    fn pine(&self, rules: &Rules, decision: &str, sizing: &Sizing) -> Result<PathBuf, PortError> {
        self.write(rules, "pine", &pine::script(rules, decision, sizing))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch;

    #[test]
    fn an_export_is_whole_and_never_replaces_another() {
        let rules = Rules { name: "../Dips {STOP}".into(), stop_pct: 2.5, ..Rules::default() };
        let folder = scratch("exports");
        let exporter = Exports::new(folder.clone());
        let (first, second) = (exporter.mql5(&rules).unwrap(), exporter.mql5(&rules).unwrap());
        assert_eq!((first, second), (folder.join("___Dips__STOP_.mq5"), folder.join("___Dips__STOP__2.mq5")));
        let text = fs::read_to_string(folder.join("___Dips__STOP_.mq5")).unwrap();
        assert!(text.contains("sd_rules(") && text.contains("2.5") && text.contains("// ../Dips {STOP}\n"));
        assert!(!text.contains("{LIBRARY}") && !text.contains("OrderSend"));
        let pine = exporter.pine(&rules, "target := LONG", &Sizing::default()).unwrap();
        assert_eq!(pine, folder.join("___Dips__STOP_.pine"));
        assert!(fs::read_to_string(pine).unwrap().contains("\ntarget := LONG\n"));
    }
}
