//! What a command says: text for a person, or JSON for a program.

use crate::Failure;
use lipgloss::{Border, Style, table::Table};
use serde_json::{Value, json};
use std::io::IsTerminal;

/// Where what a command says goes, and how.
pub struct Out {
    json: bool,
    styled: bool,
}

impl Out {
    pub fn new(json: bool) -> Out {
        Out {
            json,
            // styled only where a person is reading, and has not said no
            styled: !json
                && std::io::stdout().is_terminal()
                && std::env::var_os("NO_COLOR").is_none(),
        }
    }

    /// Whether what is said is JSON.
    pub fn is_json(&self) -> bool {
        self.json
    }

    /// Whether a person is at a terminal, to be shown progress and asked.
    pub fn is_interactive(&self) -> bool {
        !self.json && std::io::stderr().is_terminal() && std::io::stdin().is_terminal()
    }

    /// Say what a command found or did: `value` to a program, and what
    /// `text` gives to a person.
    pub fn say(&self, value: Value, text: impl FnOnce(&Out) -> String) {
        if self.json {
            println!("{value}");
            return;
        }
        let text = text(self);
        if !text.is_empty() {
            println!("{text}");
        }
    }

    /// Say that a command failed, and why.
    pub fn failed(&self, failure: &Failure) {
        if self.json {
            println!(
                "{}",
                json!({"error": {"code": failure.code(), "message": failure.to_string()}})
            );
        } else {
            eprintln!("{} {failure}", self.bad("error:"));
        }
    }

    fn style(&self, style: Style, text: &str) -> String {
        match self.styled {
            true => style.render(text),
            false => text.to_string(),
        }
    }

    /// What names something.
    pub fn name(&self, text: &str) -> String {
        self.style(Style::new().bold(), text)
    }

    /// What is of less weight.
    pub fn faint(&self, text: &str) -> String {
        self.style(Style::new().faint(), text)
    }

    /// What was added or is well.
    pub fn good(&self, text: &str) -> String {
        self.style(Style::new().foreground("2"), text)
    }

    /// What was removed or is wrong.
    pub fn bad(&self, text: &str) -> String {
        self.style(Style::new().foreground("1").bold(), text)
    }

    /// What is to be noticed.
    pub fn note(&self, text: &str) -> String {
        self.style(Style::new().foreground("3"), text)
    }

    /// Rows under headers. Nothing for no rows.
    pub fn table(&self, headers: &[&str], rows: Vec<Vec<String>>) -> String {
        if rows.is_empty() {
            return String::new();
        }
        if !self.styled {
            // columns a program can cut, and a person can read
            let mut widths: Vec<usize> = headers.iter().map(|header| header.len()).collect();
            for row in &rows {
                for (width, cell) in widths.iter_mut().zip(row) {
                    *width = (*width).max(cell.chars().count());
                }
            }
            let line = |cells: Vec<&str>| -> String {
                let padded: Vec<String> = cells
                    .iter()
                    .zip(&widths)
                    .map(|(cell, width)| format!("{cell:<width$}"))
                    .collect();
                padded.join("  ").trim_end().to_string()
            };
            let mut lines = vec![line(headers.to_vec())];
            lines.extend(
                rows.iter()
                    .map(|row| line(row.iter().map(String::as_str).collect())),
            );
            return lines.join("\n");
        }
        Table::new()
            .headers(headers.iter().copied())
            .rows(rows)
            .border(Border::rounded())
            .border_style(Style::new().faint())
            .render()
    }
}

/// A count of bytes, as a person reads one.
pub fn bytes(count: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = count as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    match unit {
        0 => format!("{count} B"),
        _ => format!("{value:.1} {}", UNITS[unit]),
    }
}
