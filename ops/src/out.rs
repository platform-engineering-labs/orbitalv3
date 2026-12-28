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

    /// Text for one cell of a table. Where a person is reading, it is
    /// wrapped to `width` and keeps its paragraphs. Otherwise it is one
    /// line, so that a row is a line.
    pub fn cell(&self, text: &str, width: usize) -> String {
        if !self.styled {
            return text.split_whitespace().collect::<Vec<_>>().join(" ");
        }
        let mut lines: Vec<String> = Vec::new();
        for paragraph in text.split("\n\n") {
            let mut line = String::new();
            for word in paragraph.split_whitespace() {
                if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
                    lines.push(std::mem::take(&mut line));
                }
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(word);
            }
            if !line.is_empty() {
                lines.push(line);
                lines.push(String::new());
            }
        }
        lines.pop();
        lines.join("\n")
    }

    /// Tables one under another: with a line between them where they have
    /// no borders to tell them apart.
    pub fn stack(&self, tables: Vec<String>) -> String {
        tables.join(if self.styled { "\n" } else { "\n\n" })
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

/// JSON that was written with no whitespace, laid out for a person: a field
/// or an element to a line, two spaces in for each object or array it is
/// within. Nothing is read into a value, so every field stays where it was
/// written.
pub fn indented(json: &str) -> String {
    let mut out = String::with_capacity(json.len() * 2);
    let mut depth = 0usize;
    let (mut in_string, mut escaped) = (false, false);
    let mut chars = json.chars().peekable();
    let line = |out: &mut String, depth: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    };
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                // one with nothing in it stays on its line
                match chars.peek() {
                    Some('}' | ']') => out.push(chars.next().unwrap_or(c)),
                    _ => {
                        depth += 1;
                        line(&mut out, depth);
                    }
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                line(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                line(&mut out, depth);
            }
            ':' => out.push_str(": "),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::indented;

    #[test]
    fn json_is_laid_out_with_its_fields_where_they_were() {
        let written = r#"{"v":1,"name":"a","s":"x:{[,\"]}","none":{},"list":[1,[],{"k":"v"}]}"#;
        let laid_out = indented(written);
        assert_eq!(
            laid_out,
            "{\n  \"v\": 1,\n  \"name\": \"a\",\n  \"s\": \"x:{[,\\\"]}\",\n  \"none\": {},\n  \"list\": [\n    1,\n    [],\n    {\n      \"k\": \"v\"\n    }\n  ]\n}"
        );
        // it says what was written, and nothing else
        let (a, b): (serde_json::Value, serde_json::Value) = (
            serde_json::from_str(written).unwrap(),
            serde_json::from_str(&laid_out).unwrap(),
        );
        assert_eq!(a, b);
    }
}
