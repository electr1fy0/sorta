use std::io::{self, IsTerminal, Write};

use serde_json::{Value, json};
use sorta_core::Error;

pub struct Output {
    pub json: bool,
}

impl Output {
    /// Prints `value` for programs, or `text` for people.
    pub fn result(&self, value: Value, text: impl FnOnce() -> String) {
        if self.json {
            print_line(&json!({"ok": true, "result": value}).to_string());
        } else {
            print_line(&safe(text().trim_end()));
        }
    }

    pub fn error(&self, error: &Error) {
        if self.json {
            print_line(&json!({"ok": false, "error": error}).to_string());
        } else {
            eprintln!("Error: {}", safe(&error.to_string()));
            if error.code == "protected_folder" {
                eprintln!("If you are sure, add --anyway.");
            }
        }
    }

    /// Whether there is a person to ask.
    pub fn can_ask(&self) -> bool {
        !self.json && io::stdin().is_terminal() && io::stdout().is_terminal()
    }
}

/// Unlike `println!`, doesn't panic when the reader has gone, as in `sorta history | head -1`.
pub fn print_line(text: &str) {
    if let Err(error) = writeln!(io::stdout(), "{text}") {
        std::process::exit(if error.kind() == io::ErrorKind::BrokenPipe { 0 } else { 1 });
    }
}

pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if value < 10.0 { format!("{value:.1} {}", UNITS[unit]) } else { format!("{value:.0} {}", UNITS[unit]) }
}

/// Shows every character, so that none can hide a part of a command or a name, or tell the terminal what to do.
pub fn visible(text: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    text.chars().map(|c| if hidden(c) { c.escape_default().to_string() } else { c.to_string() }).collect()
}

/// The same for a whole text with its own lines.
fn safe(text: &str) -> String {
    text.split('\n').map(visible).collect::<Vec<_>>().join("\n")
}

/// Quotes a path so that a shell takes it as it is.
pub fn quoted_path(path: &str) -> String {
    if path.chars().all(|c| c.is_alphanumeric() || "._-/\\:~+,@".contains(c)) {
        path.to_owned()
    } else if cfg!(windows) || !path.contains(['"', '$', '`', '\\', '!']) {
        // Every shell knows these.
        format!("\"{path}\"")
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}
