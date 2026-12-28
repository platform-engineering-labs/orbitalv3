//! What a command says: text for a person, or JSON for a program.
//!
//! There are three ways it is said:
//!
//! - **To a person at a terminal:** laid out to be read. Marks and color say
//!   what happened, tables have no borders, a version is said without its
//!   build time, and what is being done is shown as it is done.
//! - **To a pipe or a file:** plain, as it has always been: columns with two
//!   spaces between, whole ids, a line for each thing. What reads it does
//!   not have what it reads changed under it.
//! - **With `--json`:** one JSON value.
//!
//! Color never says a thing alone: each state has a word or a mark too, so
//! that it is read where `NO_COLOR` is set.

use crate::Failure;
use lipgloss::Style;
use serde_json::{Value, json};
use std::io::IsTerminal;

/// Where what a command says goes, and how.
#[derive(Clone, Copy)]
pub struct Out {
    json: bool,
    /// A person is reading standard output at a terminal.
    rich: bool,
    /// A person is reading standard error at a terminal.
    rich_err: bool,
    color: bool,
    /// Whether the terminal takes marks that are not ASCII.
    unicode: bool,
}

/// The marks a command says with, each with what stands for it in ASCII.
#[derive(Clone, Copy)]
pub enum Mark {
    /// A step that finished.
    Ok,
    /// An error.
    Failed,
    /// A warning.
    Warning,
    /// A package that is installed, updated and removed by a change.
    Add,
    Up,
    Down,
    Remove,
    /// A release that is installed, and one that is not.
    Here,
    Other,
    /// Between a version and the one that takes its place.
    To,
}

/// How long a line of text is as it is seen: what styles it is not counted.
pub fn width(text: &str) -> usize {
    let mut count = 0;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // an escape sequence, up to the letter that ends it
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            count += 1;
        }
    }
    count
}

/// `text`, with spaces after it to `to` as it is seen.
pub fn pad(text: &str, to: usize) -> String {
    format!("{text}{}", " ".repeat(to.saturating_sub(width(text))))
}

/// Whether the terminal takes marks that are not ASCII: unless its locale
/// says it does not. One that says nothing is taken to.
fn takes_unicode() -> bool {
    let said = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty());
    match said {
        Some(locale) => {
            let locale = locale.to_lowercase();
            locale.contains("utf-8") || locale.contains("utf8")
        }
        None => true,
    }
}

impl Out {
    pub fn new(json: bool) -> Out {
        Out {
            json,
            rich: !json && std::io::stdout().is_terminal(),
            rich_err: !json && std::io::stderr().is_terminal(),
            color: std::env::var_os("NO_COLOR").is_none(),
            unicode: takes_unicode(),
        }
    }

    /// One that says things as it is told to, whatever it is run at.
    #[cfg(test)]
    pub fn of(rich: bool, color: bool, unicode: bool) -> Out {
        Out {
            json: false,
            rich,
            rich_err: rich,
            color,
            unicode,
        }
    }

    /// This, for what is said on standard error: styled as standard error
    /// is read, whatever standard output is.
    pub fn for_err(&self) -> Out {
        Out {
            rich: self.rich_err,
            ..*self
        }
    }

    /// Whether what is said is JSON.
    pub fn is_json(&self) -> bool {
        self.json
    }

    /// Whether a person is reading standard output at a terminal, and it is
    /// laid out for one.
    pub fn is_rich(&self) -> bool {
        self.rich
    }

    /// Whether a person is reading standard error at a terminal, where what
    /// is being done is shown.
    pub fn is_rich_err(&self) -> bool {
        self.rich_err
    }

    pub fn has_color(&self) -> bool {
        self.color
    }

    pub fn has_unicode(&self) -> bool {
        self.unicode
    }

    /// Whether a person is at a terminal, to be asked.
    pub fn is_interactive(&self) -> bool {
        !self.json && std::io::stderr().is_terminal() && std::io::stdin().is_terminal()
    }

    /// Say what a command found or did: `value` to a program, and what
    /// `text` gives to a person.
    pub fn say(&self, value: Value, text: impl FnOnce(&Out) -> String) {
        // what was being shown is done with before the answer is said
        crate::progress::settle();
        if self.json {
            println!("{value}");
            return;
        }
        let text = text(self);
        if !text.is_empty() {
            println!("{text}");
        }
    }

    /// Say that something was done: as [`Out::say`], with the mark of a step
    /// that finished before it where a person is reading.
    pub fn did(&self, value: Value, text: impl FnOnce(&Out) -> String) {
        self.say(value, |out| match out.rich {
            true => format!("{} {}", out.mark(Mark::Ok), text(out)),
            false => text(out),
        });
    }

    /// A message of some weight, as it is said on standard error: the
    /// headline, and under it what there is more to say. To a pipe it is
    /// one line, `kind: message`, as it has always been.
    fn message(&self, mark: Mark, kind: &str, text: &str) -> String {
        self.advised(mark, kind, text, None)
    }

    /// [`Out::message`], with what to do about it: on a line of its own,
    /// faint, under the rest.
    fn advised(&self, mark: Mark, kind: &str, text: &str, hint: Option<&str>) -> String {
        // as standard error is read, whatever standard output is: one that
        // is kept in a file has nothing in it that styles it
        let to_err = self.for_err();
        let colored = |text: &str| match mark {
            Mark::Failed => to_err.bad(text),
            Mark::Warning => to_err.note(text),
            _ => to_err.accent(text),
        };
        if !self.rich_err {
            let said = format!("{} {text}", colored(&format!("{kind}:")));
            return match hint {
                Some(hint) => format!("{said}\nhint: {hint}"),
                None => said,
            };
        }
        // "what went wrong: why, and what to do" is a headline and the rest
        let (headline, rest) = match text.split_once(": ") {
            Some((headline, rest)) if headline.len() <= 72 && !rest.is_empty() => {
                (headline, Some(rest))
            }
            _ => (text, None),
        };
        let mut said = format!("{} {} {headline}", to_err.mark(mark), colored(kind));
        if let Some(rest) = rest {
            for line in wrapped(rest, 76) {
                said.push_str(&format!("\n    {line}"));
            }
        }
        if let Some(hint) = hint {
            for (at, line) in wrapped(hint, 70).into_iter().enumerate() {
                let line = match at {
                    0 => format!("hint: {line}"),
                    _ => format!("      {line}"),
                };
                said.push_str(&format!("\n    {}", to_err.faint(&line)));
            }
        }
        said
    }

    /// Say that a command failed, and why.
    pub fn failed(&self, failure: &Failure) {
        if self.json {
            println!(
                "{}",
                json!({"error": {
                    "code": failure.code(),
                    "message": failure.to_string(),
                    "hint": failure.hint(),
                }})
            );
        } else {
            crate::progress::line(&self.advised(
                Mark::Failed,
                "error",
                &failure.to_string(),
                failure.hint().as_deref(),
            ));
        }
    }

    /// Say something that went wrong and stopped nothing, on standard
    /// error. Nothing is said to a program.
    pub fn warning(&self, text: &str) {
        if !self.json {
            crate::progress::line(&self.message(Mark::Warning, "warning", text));
        }
    }

    /// A warning of something that failed and stopped nothing, with what to
    /// do about it where the failure has something.
    pub fn warning_of(&self, text: &str, hint: Option<&str>) {
        if !self.json {
            crate::progress::line(&self.advised(Mark::Warning, "warning", text, hint));
        }
    }

    /// Say something the user is to know, on standard error. Nothing is
    /// said to a program.
    pub fn notice(&self, text: &str) {
        if !self.json {
            crate::progress::line(&self.message(Mark::Other, "note", text));
        }
    }

    /// What is logged, as it is said on standard error.
    pub fn logged(&self, level: log::Level, text: &str) -> String {
        match level {
            log::Level::Error => self.message(Mark::Failed, "error", text),
            log::Level::Warn => self.message(Mark::Warning, "warning", text),
            level => self.faint(&format!("{}: {text}", level.as_str().to_lowercase())),
        }
    }

    /// A mark, as the terminal takes it, in its color.
    pub fn mark(&self, mark: Mark) -> String {
        let (unicode, ascii) = match mark {
            Mark::Ok => ("✓", "ok"),
            Mark::Failed => ("✗", "x"),
            Mark::Warning => ("!", "!"),
            Mark::Add => ("+", "+"),
            Mark::Up => ("↑", "^"),
            Mark::Down => ("↓", "v"),
            Mark::Remove => ("−", "-"),
            Mark::Here => ("●", "*"),
            Mark::Other => ("○", "o"),
            Mark::To => ("→", "->"),
        };
        let text = if self.unicode { unicode } else { ascii };
        match mark {
            Mark::Ok | Mark::Add | Mark::Here => self.good(text),
            Mark::Failed | Mark::Remove => self.bad(text),
            Mark::Warning | Mark::Down => self.note(text),
            Mark::Up | Mark::Other => self.accent(text),
            Mark::To => self.faint(text),
        }
    }

    fn style(&self, style: Style, text: &str) -> String {
        match self.rich && self.color {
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

    /// What is new, or is a version to move to.
    pub fn accent(&self, text: &str) -> String {
        self.style(Style::new().foreground("6"), text)
    }

    /// A version, as it is said: to a person its release, without the time
    /// it was built, and whole otherwise.
    pub fn version(&self, version: &orbital::Version) -> String {
        match self.rich {
            true => version.release().to_string(),
            false => version.to_string(),
        }
    }

    /// The day a version was built, as `2026-12-24`, or nothing for one
    /// that names a release.
    pub fn built(&self, version: &orbital::Version) -> String {
        match version.build_time {
            Some(time) => format!("{:04}-{:02}-{:02}", time.year(), time.month(), time.day()),
            None => String::new(),
        }
    }

    /// Text for one cell of a table. Where a person is reading, it is
    /// wrapped to `width` and keeps its paragraphs. Otherwise it is one
    /// line, so that a row is a line.
    pub fn cell(&self, text: &str, width: usize) -> String {
        if !self.rich {
            return text.split_whitespace().collect::<Vec<_>>().join(" ");
        }
        let mut lines: Vec<String> = Vec::new();
        for paragraph in text.split("\n\n") {
            let wrapped = wrapped(paragraph, width);
            if !wrapped.is_empty() {
                lines.extend(wrapped);
                lines.push(String::new());
            }
        }
        lines.pop();
        lines.join("\n")
    }

    /// Tables one under another, with a line between them.
    pub fn stack(&self, tables: Vec<String>) -> String {
        tables.join("\n\n")
    }

    /// Rows under headers. Nothing for no rows.
    ///
    /// To a person: two spaces in, three between columns, the headers in
    /// capitals and faint, and no borders. A table whose headers are all
    /// empty has no line of them. A cell of more than one line takes as
    /// many lines of its row. To a pipe: the headers as they are and two
    /// spaces between columns, as it has always been.
    pub fn table(&self, headers: &[&str], rows: Vec<Vec<String>>) -> String {
        if rows.is_empty() {
            return String::new();
        }
        let (indent, gap) = match self.rich {
            true => ("  ", "   "),
            false => ("", "  "),
        };
        let headers: Vec<String> = headers
            .iter()
            .map(|header| match self.rich {
                true => header.to_uppercase(),
                false => header.to_string(),
            })
            .collect();
        let mut widths: Vec<usize> = headers.iter().map(|header| width(header)).collect();
        for row in &rows {
            for (at, cell) in row.iter().enumerate() {
                let widest = cell.lines().map(width).max().unwrap_or(0);
                match widths.get_mut(at) {
                    Some(width) => *width = (*width).max(widest),
                    None => widths.push(widest),
                }
            }
        }
        let line = |cells: Vec<&str>| -> String {
            let padded: Vec<String> = cells
                .iter()
                .zip(&widths)
                .map(|(cell, width)| pad(cell, *width))
                .collect();
            format!("{indent}{}", padded.join(gap))
                .trim_end()
                .to_string()
        };
        let mut lines = Vec::new();
        if !self.rich || headers.iter().any(|header| !header.is_empty()) {
            let said = line(headers.iter().map(String::as_str).collect());
            lines.push(match self.rich {
                true => self.faint(&said),
                false => said,
            });
        }
        for row in &rows {
            let height = row
                .iter()
                .map(|cell| cell.lines().count())
                .max()
                .unwrap_or(1);
            for at in 0..height.max(1) {
                lines.push(line(
                    row.iter()
                        .map(|cell| cell.lines().nth(at).unwrap_or(""))
                        .collect(),
                ));
            }
        }
        lines.join("\n")
    }
}

/// Text as lines of at most `width` characters, broken between words.
pub fn wrapped(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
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
    }
    lines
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
    use super::{Mark, Out, indented, pad, width, wrapped};

    fn rows() -> Vec<Vec<String>> {
        vec![
            vec![
                "a.example/app".to_string(),
                "1.2.3".to_string(),
                String::new(),
            ],
            vec![
                "a.example/lib".to_string(),
                "10.0.0".to_string(),
                "frozen".to_string(),
            ],
        ]
    }

    #[test]
    fn a_table_is_plain_to_a_pipe_and_laid_out_for_a_person() {
        // to a pipe: the headers as they are, two spaces between, no indent
        let piped = Out::of(false, false, false);
        assert_eq!(
            piped.table(&["package", "version", ""], rows()),
            "package        version\na.example/app  1.2.3\na.example/lib  10.0.0   frozen"
        );
        // to a person: in from the edge, three spaces between, the headers
        // in capitals, and no border anywhere
        let person = Out::of(true, false, true);
        assert_eq!(
            person.table(&["package", "version", ""], rows()),
            "  PACKAGE         VERSION\n  a.example/app   1.2.3\n  a.example/lib   10.0.0    frozen"
        );
        // headers that are all empty are no line, and no rows are nothing
        assert_eq!(
            person.table(&["", ""], vec![vec!["a".into(), "b".into()]]),
            "  a   b"
        );
        assert_eq!(person.table(&["x"], Vec::new()), "");
        // a cell of two lines takes two lines of its row
        assert_eq!(
            person.table(&["", ""], vec![vec!["k".into(), "one\ntwo".into()]]),
            "  k   one\n      two"
        );
    }

    #[test]
    fn what_styles_text_is_not_counted_in_its_width() {
        let colored = Out::of(true, true, true);
        let name = colored.name("app");
        assert_ne!(name, "app");
        assert_eq!(width(&name), 3);
        assert_eq!(width(&pad(&name, 6)), 6);
        // and a table of styled cells lines up as one of plain cells does
        let styled = colored.table(
            &["", ""],
            vec![
                vec![colored.name("a"), "1".into()],
                vec![colored.good("bbb"), "2".into()],
            ],
        );
        let seen: Vec<usize> = styled.lines().map(width).collect();
        assert_eq!(seen, [9, 9]);
        // with no color, nothing styles it
        assert_eq!(Out::of(true, false, true).name("app"), "app");
    }

    #[test]
    fn a_mark_has_a_word_where_the_terminal_takes_only_ascii() {
        let plain = Out::of(true, false, false);
        assert_eq!(plain.mark(Mark::Ok), "ok");
        assert_eq!(plain.mark(Mark::Up), "^");
        assert_eq!(plain.mark(Mark::To), "->");
        let marks = Out::of(true, false, true);
        assert_eq!(marks.mark(Mark::Ok), "✓");
        assert_eq!(marks.mark(Mark::To), "→");
    }

    #[test]
    fn a_message_is_a_headline_and_what_follows_it() {
        // to a pipe: one line, as it has always been
        let piped = Out::of(false, false, false);
        assert_eq!(
            piped.logged(log::Level::Warn, "failed to refresh a/b: no answer"),
            "warning: failed to refresh a/b: no answer"
        );
        // to a person: the headline, and the rest in under it, wrapped
        let person = Out::of(true, false, true);
        assert_eq!(
            person.logged(log::Level::Warn, "failed to refresh a/b: no answer"),
            "! warning failed to refresh a/b\n    no answer"
        );
        assert_eq!(
            person.logged(log::Level::Error, "package x not found"),
            "✗ error package x not found"
        );
        let long = format!("it failed: {}", "word ".repeat(30));
        let said = person.logged(log::Level::Error, &long);
        assert!(said.lines().count() > 2, "{said}");
        assert!(
            said.lines().all(|line| line.chars().count() <= 80),
            "{said}"
        );
        assert_eq!(wrapped("a b c", 3), ["a b", "c"]);
    }

    #[test]
    fn a_version_is_said_without_its_build_time_to_a_person() {
        let version: orbital::Version = "1.2.3_20261224T174813Z".parse().unwrap();
        assert_eq!(Out::of(true, false, true).version(&version), "1.2.3");
        assert_eq!(
            Out::of(false, false, true).version(&version),
            "1.2.3_20261224T174813Z"
        );
        assert_eq!(Out::of(true, false, true).built(&version), "2026-12-24");
        let release: orbital::Version = "1.2.3".parse().unwrap();
        assert_eq!(Out::of(true, false, true).built(&release), "");
    }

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
