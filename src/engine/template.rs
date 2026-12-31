//! Templates: text with Pkl in it, from which a file is written when a
//! tree is configured.
//!
//! A template is a file that is named `.otpl`, as in
//! `share/app/server.conf.otpl`: that is how they are named, and nothing
//! here holds one to it.
//!
//! | Written | Is |
//! | --- | --- |
//! | `<%= expression %>` | a Pkl expression, whose value is written |
//! | `<% code %>` | a piece of a Pkl object body: `for (x in xs) {`, `when (c) {`, `} else {`, `}`, `local x = …` |
//! | `<%# words %>` | a comment, which writes nothing |
//! | `<%%` and `%%>` | a `<%` and a `%>` that are text |
//!
//! Everything else is text, and is written as it is.
//!
//! - **A line that holds only tags that write nothing leaves no line:** the
//!   blanks before them and between them are not written, nor is the end of
//!   the line. A tag that writes nothing is one of code or a comment, and a
//!   blank is a space or a tab.
//! - **`<%-` takes the blanks before it, and `-%>` the blanks after it and
//!   the end of the line,** where a line is to be joined to the next for
//!   another reason.
//! - The end of a line is a line feed, or a carriage return and a line feed.
//! - A tag ends at the first `%>` that has no `%` before it, and a `%%>`
//!   in one is a `%>` there.
//!
//! A template is made into a Pkl module, which is evaluated: its text is an
//! element of a listing, an expression is an element that is interpolated,
//! and code is put in as it is, since what Pkl generates with is a member
//! of an object body already. What makes the module is text for text, and
//! evaluates nothing.

use super::treefile::{member, quoted, setting_value, written};
use crate::{Error, Result, tree::Setting};

/// A piece of a template.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Text(String),
    Expr(String),
    Code(String),
    Comment,
}

/// A piece, with the line of the template it begins on, and for a tag
/// whether it takes the blanks before it and what is after it.
#[derive(Clone, Debug)]
struct Placed {
    line: usize,
    piece: Piece,
    left: bool,
    right: bool,
}

impl Placed {
    /// Whether it is a tag that writes nothing.
    fn quiet(&self) -> bool {
        matches!(self.piece, Piece::Code(_) | Piece::Comment)
    }
}

fn blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// The pieces of a template, in order.
///
/// # Errors
///
/// [`Error::InvalidTemplate`] for a tag that is not closed, with its line.
fn pieces(source: &str) -> Result<Vec<Placed>> {
    let mut out: Vec<Placed> = Vec::new();
    let mut rest = source;
    let mut line = 1;
    let mut text = String::new();
    let mut text_line = 1;
    let flush = |text: &mut String, text_line: usize, out: &mut Vec<Placed>| {
        if !text.is_empty() {
            out.push(Placed {
                line: text_line,
                piece: Piece::Text(std::mem::take(text)),
                left: false,
                right: false,
            });
        }
    };
    loop {
        let Some(at) = rest.find("<%") else {
            if text.is_empty() {
                text_line = line;
            }
            text.push_str(rest);
            break;
        };
        let (before, after) = rest.split_at(at);
        if text.is_empty() {
            text_line = line;
        }
        text.push_str(before);
        line += before.matches('\n').count();
        let after = &after[2..];
        if let Some(literal) = after.strip_prefix('%') {
            // kept as it is written, and made a `<%` when the text is done
            text.push_str("<%%");
            rest = literal;
            continue;
        }
        // the first `%>` with no `%` before it
        let mut from = 0;
        let end = loop {
            let Some(found) = after[from..].find("%>").map(|at| at + from) else {
                return Err(Error::InvalidTemplate(format!(
                    "line {line}: a `<%` that is not closed"
                )));
            };
            if found > 0 && after.as_bytes()[found - 1] == b'%' {
                from = found + 2;
                continue;
            }
            break found;
        };
        flush(&mut text, text_line, &mut out);
        let mut body = &after[..end];
        let tag_line = line;
        line += body.matches('\n').count();
        rest = &after[end + 2..];
        let left = body.starts_with('-');
        if left {
            body = &body[1..];
        }
        let right = body.ends_with('-') && body.len() > 1;
        if right {
            body = &body[..body.len() - 1];
        }
        let said = |body: &str| body.replace("%%>", "%>");
        // what is in a tag begins on the line it is first written on, which
        // is not the tag's where lines are left before it
        let inside = match body.strip_prefix('=') {
            Some(expr) => expr,
            None => body,
        };
        let before = inside.len() - inside.trim_start().len();
        let begins = tag_line + inside[..before].matches('\n').count();
        let piece = match body.chars().next() {
            Some('#') => Piece::Comment,
            Some('=') => Piece::Expr(said(body[1..].trim())),
            _ => Piece::Code(said(body.trim())),
        };
        out.push(Placed {
            line: begins,
            piece,
            left,
            right,
        });
    }
    flush(&mut text, text_line, &mut out);

    // A line that holds only tags that write nothing leaves no line. The
    // line a tag is on is looked at from the tag outward: before it, back
    // to the start of the line, and after it, on to its end.
    let alone: Vec<bool> = (0..out.len())
        .map(|at| {
            if !out[at].quiet() {
                return false;
            }
            let before = out[..at].iter().rev().try_for_each(|one| match &one.piece {
                // back to the start of the line: and the line is blank so far
                Piece::Text(text) => match text.rfind('\n') {
                    Some(newline) if text[newline + 1..].chars().all(blank) => Err(true),
                    Some(_) => Err(false),
                    None if text.chars().all(blank) => Ok(()),
                    None => Err(false),
                },
                Piece::Expr(_) => Err(false),
                // one that began on a line before is where this line begins
                _ => Ok(()),
            });
            let after = out[at + 1..].iter().try_for_each(|one| match &one.piece {
                Piece::Text(text) => match text.find('\n') {
                    // a line may end with a carriage return before its end
                    Some(newline)
                        if text[..newline]
                            .strip_suffix('\r')
                            .unwrap_or(&text[..newline])
                            .chars()
                            .all(blank) =>
                    {
                        Err(true)
                    }
                    Some(_) => Err(false),
                    None if text.chars().all(blank) => Ok(()),
                    None => Err(false),
                },
                Piece::Expr(_) => Err(false),
                Piece::Code(code) if code.contains('\n') => Err(true),
                _ => Ok(()),
            });
            // the start of the template is the start of a line, and its end
            // the end of one
            before.err().unwrap_or(true) && after.err().unwrap_or(true)
        })
        .collect();
    for at in 0..out.len() {
        let (takes_before, takes_after) = (alone[at] || out[at].left, alone[at] || out[at].right);
        if takes_before
            && at > 0
            && let Piece::Text(text) = &mut out[at - 1].piece
        {
            let kept = text.trim_end_matches(blank).len();
            text.truncate(kept);
        }
        if takes_after && at + 1 < out.len() {
            let next = &mut out[at + 1];
            if let Piece::Text(text) = &mut next.piece {
                let rest = text.trim_start_matches(blank);
                match rest
                    .strip_prefix("\r\n")
                    .or_else(|| rest.strip_prefix('\n'))
                {
                    Some(after_line) => {
                        next.line += 1;
                        *text = after_line.to_string();
                    }
                    None => *text = rest.to_string(),
                }
            }
        }
    }
    // and what is text for a tag is the tag
    for one in &mut out {
        if let Piece::Text(text) = &mut one.piece {
            *text = text.replace("<%%", "<%").replace("%%>", "%>");
        }
    }
    out.retain(|one| !matches!(&one.piece, Piece::Text(text) if text.is_empty()));
    Ok(out)
}

/// A template as a Pkl module, and for each line of the module the line of
/// the template it is from: 0, for one that is from none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compiled {
    pub module: String,
    pub lines: Vec<usize>,
}

/// Make the template `source` a Pkl module. `roots` is what a template
/// reads, as Pkl that says each by its name: see [`roots`]. The module
/// evaluates to `text`, what the template writes.
///
/// # Errors
///
/// [`Error::InvalidTemplate`] for a tag that is not closed.
pub fn compile(source: &str, roots: &str) -> Result<Compiled> {
    let mut lines: Vec<(usize, String)> = roots.lines().map(|line| (0, line.to_string())).collect();
    lines.push((0, "local __parts: Listing<String> = new {".to_string()));
    for placed in pieces(source)? {
        match placed.piece {
            Piece::Text(text) => lines.push((placed.line, format!("  {}", quoted(&text)))),
            // whatever it is, as interpolation writes it: and on one line,
            // since a string that is written on one does not go on
            Piece::Expr(expr) => {
                let one_line: Vec<&str> = expr.lines().map(str::trim).collect();
                lines.push((placed.line, format!("  \"\\({})\"", one_line.join(" "))));
            }
            Piece::Code(code) => {
                for (at, part) in code.lines().enumerate() {
                    lines.push((placed.line + at, format!("  {}", part.trim_end())));
                }
            }
            Piece::Comment => {}
        }
    }
    lines.push((0, "}".to_string()));
    lines.push((0, "text = __parts.join(\"\")".to_string()));
    Ok(Compiled {
        lines: lines.iter().map(|(line, _)| *line).collect(),
        module: lines.into_iter().map(|(_, text)| text + "\n").collect(),
    })
}

/// Evaluate the template `source` with what it reads, `roots`: what it
/// writes. `named` is what the template is called where it cannot be
/// evaluated: its path, say.
///
/// It reads nothing: not the environment, and no file.
///
/// # Errors
///
/// [`Error::InvalidTemplate`] for a tag that is not closed, and
/// [`Error::Pkl`] where it cannot be evaluated, with the line of the
/// template where the evaluator knows it.
pub fn render(source: &str, roots: &str, named: &str) -> Result<String> {
    let compiled = compile(source, roots).map_err(|error| match error {
        Error::InvalidTemplate(why) => Error::InvalidTemplate(format!("{named}: {why}")),
        other => other,
    })?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("template.pkl");
    std::fs::write(&path, &compiled.module).map_err(crate::error::io_at(&path))?;
    let evaluated = crate::schema::evaluate(
        &path,
        crate::schema::Options {
            what: "the template",
            written_here: true,
            lines: Some(compiled.lines),
            alone: true,
            ..Default::default()
        },
    )
    .map_err(|error| match error {
        // which template it is is said, since many are evaluated together
        Error::Pkl(why) => {
            Error::Pkl(why.replacen("the template", &format!("the template {named}"), 1))
        }
        other => other,
    })?;
    match evaluated.get("text") {
        Some(serde_json::Value::String(text)) => Ok(text.clone()),
        _ => Err(Error::Pkl(format!(
            "the template {named} cannot be evaluated: it did not come to text"
        ))),
    }
}

/// The package a template is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Of {
    pub name: String,
    pub publisher: String,
    /// The release it is, `1.4.0`, without when it was built.
    pub version: String,
}

/// The tree a template is written in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct In {
    pub root: String,
    pub os: String,
    pub arch: String,
    /// What the properties of the tree's Treefiles came to.
    pub properties: Vec<Setting>,
}

/// A value as a template reads it. What has names is an object whose
/// members are read by their names, `upstream.url`, and what is a list is
/// a listing: the rest is as Pkl writes it.
fn readable(value: &serde_json::Value) -> String {
    use serde_json::Value;
    match value {
        Value::Array(values) => {
            let inner: Vec<String> = values.iter().map(readable).collect();
            match inner.is_empty() {
                true => "new Listing {}".to_string(),
                false => format!("new Listing {{ {} }}", inner.join("; ")),
            }
        }
        Value::Object(values) => {
            let inner: Vec<String> = values
                .iter()
                .map(|(name, value)| format!("{} = {}", member(name), readable(value)))
                .collect();
            match inner.is_empty() {
                true => "new Dynamic {}".to_string(),
                false => format!("new Dynamic {{ {} }}", inner.join("; ")),
            }
        }
        plain => written(plain),
    }
}

/// The settings of `sys` that are a size of memory, and are read as one.
const SIZES: [&str; 3] = ["memory", "memory_limit", "memory_usable"];
/// The settings of `sys` that are there only where there is one: a
/// template reads the others as null, and does not fail for them.
const SOMETIMES: [&str; 3] = ["cores_limit", "domain", "memory_limit"];

/// What a template reads, as the Pkl that says it: `cfg`, `pkg`, `tree`
/// and `sys`.
///
/// - `cfg` is what the tree was told, by namespace: `told` is each setting
///   with its namespace, in the order of the namespaces and then the names.
/// - `pkg` is the package the template is of.
/// - `tree` is the tree, with what the properties of its Treefiles came to
///   as `tree.properties`.
/// - `sys` is what the machine is. Its memory is a size, `16.gib` say, and
///   what it has only sometimes is null where it has not.
///
/// A name that is not there is an error when it is read: each is an object
/// that has what it has and no more. A setting that is a mapping is one
/// too, so that what is in it is read by its name.
pub fn roots(told: &[(String, Setting)], of: &Of, within: &In, machine: &[Setting]) -> String {
    let mut out = String::new();
    let literal = |setting: &Setting| readable(&setting_value(setting));
    out.push_str("local cfg = new Dynamic {\n");
    let mut namespace: Option<&str> = None;
    for (of_namespace, setting) in told {
        if namespace != Some(of_namespace.as_str()) {
            if namespace.is_some() {
                out.push_str("  }\n");
            }
            out.push_str(&format!("  {} = new Dynamic {{\n", member(of_namespace)));
            namespace = Some(of_namespace);
        }
        out.push_str(&format!(
            "    {} = {}\n",
            member(&setting.name),
            literal(setting)
        ));
    }
    if namespace.is_some() {
        out.push_str("  }\n");
    }
    out.push_str("}\n");
    out.push_str(&format!(
        "local pkg = new Dynamic {{\n  name = {}\n  publisher = {}\n  version = {}\n}}\n",
        quoted(&of.name),
        quoted(&of.publisher),
        quoted(&of.version)
    ));
    out.push_str(&format!(
        "local tree = new Dynamic {{\n  root = {}\n  os = {}\n  arch = {}\n  properties = new Dynamic {{\n",
        quoted(&within.root),
        quoted(&within.os),
        quoted(&within.arch)
    ));
    for property in &within.properties {
        out.push_str(&format!(
            "    {} = {}\n",
            member(&property.name),
            literal(property)
        ));
    }
    out.push_str("  }\n}\n");
    out.push_str("local sys = new Dynamic {\n");
    for name in SOMETIMES {
        if !machine.iter().any(|setting| setting.name == name) {
            out.push_str(&format!("  {name} = null\n"));
        }
    }
    for setting in machine {
        let value = match SIZES.contains(&setting.name.as_str()) {
            true => format!("{}.b", setting.value),
            false => literal(setting),
        };
        out.push_str(&format!("  {} = {value}\n", member(&setting.name)));
    }
    out.push_str("}\n");
    out
}
