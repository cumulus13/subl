use anstyle::{AnsiColor, Style};

pub const RED: Style = AnsiColor::Red.on_default().bold();
pub const GREEN: Style = AnsiColor::Green.on_default();
pub const YELLOW: Style = AnsiColor::Yellow.on_default();
pub const BLUE: Style = AnsiColor::BrightBlue.on_default();
pub const CYAN: Style = AnsiColor::Cyan.on_default().bold();
pub const DIM: Style = Style::new().dimmed();

pub fn paint(style: Style, text: impl std::fmt::Display) -> String {
    format!("{style}{text}{style:#}")
}

/// Colorize a JSON value by type (compact form).
pub fn json(v: &serde_json::Value) -> String {
    use serde_json::Value::*;
    match v {
        Null => paint(DIM, "null"),
        Bool(_) => paint(YELLOW, v),
        Number(_) => paint(BLUE, v),
        String(_) => paint(GREEN, v),
        Array(a) => format!("[{}]", a.iter().map(json).collect::<Vec<_>>().join(", ")),
        Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| format!("{}: {}", paint(CYAN, format!("\"{k}\"")), json(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

pub fn ok(msg: impl std::fmt::Display) {
    anstream::println!("{} {msg}", paint(GREEN, "✓"));
}

pub fn warn(msg: impl std::fmt::Display) {
    anstream::eprintln!("{} {msg}", paint(YELLOW, "warning:"));
}
