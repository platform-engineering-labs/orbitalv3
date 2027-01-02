//! What `--help` says: the help of every command, laid out as the rest of
//! what `ops` says is.
//!
//! clap knows what a command is: its usage, its arguments and options, and
//! what each is said to do. How that is laid out is here, so that help reads
//! as a table of `ops` does:
//!
//! - **A heading** is in capitals and faint, as the headers of a table are.
//! - **A row** is two spaces in, with three between what is named and what
//!   it does, which is wrapped beside the name and never under it.
//! - **What is typed as it is**, a command or `--channel`, is bold, as a name
//!   is. **What stands for something to be given**, `<CHANNEL>`, is faint.
//! - **What else there is to know of an option** is faint, each on a line of
//!   its own under what the option does: `default: `, `env: `, `values: `.
//!
//! Nothing is said by color alone: with `NO_COLOR`, or to a pipe, the text
//! and the layout are the same, and nothing styles them.
//!
//! `-h` and `--help` say the same thing, which is all there is: the long
//! about of a command and the long help of an option, where they have one.

use crate::out::{self, Out};
use clap::{Arg, Command};

/// What the help of the first command has that the others do not. Its
/// commands are listed before its options, which are one section: what
/// every command has is the first command's own.
pub struct Root<'a> {
    /// Its commands, under what each is for: a title and the names under it.
    /// A command that is in none is listed after them, under `COMMANDS`.
    pub groups: &'a [(&'a str, &'a [&'a str])],
    /// What it ends with: tables of two columns, each under its title.
    pub closing: &'a [(&'a str, &'a [(&'a str, &'a str)])],
}

/// The widest help is: a line is not read across more than this.
const WIDEST: usize = 100;
/// How wide help is where the terminal does not say how wide it is.
const UNKNOWN: usize = 80;
/// The least that what a thing does is wrapped to, however narrow the
/// terminal and however long the names beside it.
const NARROWEST: usize = 24;
/// What a row is in from the edge by, and what is between its columns.
const INDENT: &str = "  ";
const GAP: &str = "   ";

/// How wide help is: as the terminal is, and no wider than [`WIDEST`].
/// Piped to a pager it is still as wide as the terminal that is read at,
/// and with no terminal at all it is [`UNKNOWN`].
pub fn width() -> usize {
    match terminal_size::terminal_size() {
        Some((terminal_size::Width(columns), _)) => usize::from(columns).min(WIDEST),
        None => UNKNOWN,
    }
}

/// `command`, with every command of it given the help that is rendered
/// here, at any depth.
///
/// This is done once the command is whole: what is added to it afterwards
/// is not in its help. What is rendered is a copy that clap has built, since
/// only a built command knows its whole name (`ops repo add`), the options
/// of the commands above it, and clap's own `--help` and `help`. The help is
/// then given to `command` itself, each by its name.
pub fn given(command: Command, out: &Out, width: usize, root: &Root<'_>) -> Command {
    let mut built = command.clone();
    built.build();
    each(command, &mut built, out, width, Some(root))
}

fn each(
    mut command: Command,
    built: &mut Command,
    out: &Out,
    width: usize,
    root: Option<&Root<'_>>,
) -> Command {
    let names: Vec<String> = command
        .get_subcommands()
        .map(|sub| sub.get_name().to_string())
        .collect();
    for name in names {
        if let Some(built) = built.find_subcommand_mut(&name) {
            command = command.mut_subcommand(&name, |sub| each(sub, built, out, width, None));
        }
    }
    command.override_help(render(built, out, width, root))
}

/// One row: what is named, what it does, and what else there is to know.
struct Row {
    name: String,
    about: String,
    hints: Vec<String>,
    /// Whether it is an option, whose names line up with every other
    /// option's, under whatever heading.
    option: bool,
}

/// What else there is to know of an option, in the order it is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Hint {
    Default,
    Env,
    Values,
}

impl Hint {
    /// What it is said as, and what clap writes it as in brackets.
    const ALL: [(Hint, &'static str, &'static str); 3] = [
        (Hint::Default, "default", "[default:"),
        (Hint::Env, "env", "[env:"),
        (Hint::Values, "values", "[possible values:"),
    ];

    fn said(self) -> &'static str {
        match self {
            Hint::Default => "default",
            Hint::Env => "env",
            Hint::Values => "values",
        }
    }
}

/// The help of a built command, as text.
fn render(built: &mut Command, out: &Out, width: usize, root: Option<&Root<'_>>) -> String {
    let mut sections: Vec<String> = Vec::new();
    let about = built
        .get_long_about()
        .or_else(|| built.get_about())
        .map(|about| about.to_string())
        .unwrap_or_default();
    let about = paragraphs(&about, width).join("\n");
    if !about.is_empty() {
        sections.push(about);
    }

    // clap's own usage, which knows what is required and what is not
    let usage = built.render_usage().to_string();
    let usage: Vec<String> = usage
        .lines()
        .map(|line| line.trim())
        .map(|line| line.strip_prefix("Usage:").unwrap_or(line).trim())
        .filter(|line| !line.is_empty())
        .map(|line| format!("{INDENT}{}", marked(out, line)))
        .collect();
    sections.push(format!("{}\n{}", heading(out, "Usage"), usage.join("\n")));

    // A command's own come before those every command has, and each is
    // under the heading it was given. The first command has no command
    // above it: what every command has is its own, so its options are one
    // section, with clap's `--help` last.
    let mut after: Vec<String> = Vec::new();
    let mut arguments: Vec<&Arg> = built
        .get_arguments()
        .filter(|arg| !arg.is_hide_set())
        .collect();
    arguments.sort_by_key(|arg| match root {
        Some(_) => (arg.get_id() == "help", arg.get_display_order()),
        None => (arg.is_global_set(), arg.get_display_order()),
    });
    let mut titled: Vec<(String, Vec<Row>)> = vec![
        ("Arguments".to_string(), Vec::new()),
        ("Options".to_string(), Vec::new()),
    ];
    for arg in arguments {
        let title = match (arg.get_help_heading(), arg.is_positional()) {
            (_, false) if root.is_some() => "Options",
            (Some(title), _) => title,
            (None, true) => "Arguments",
            (None, false) => "Options",
        };
        let row = row_of(arg);
        match titled.iter_mut().find(|(held, _)| held == title) {
            Some((_, rows)) => rows.push(row),
            None => titled.push((title.to_string(), vec![row])),
        }
    }
    let options = widest(
        titled
            .iter()
            .flat_map(|(_, rows)| rows)
            .filter(|row| row.option),
    );
    for (title, rows) in &titled {
        if rows.is_empty() {
            continue;
        }
        let beside = match rows.iter().any(|row| row.option) {
            true => options,
            false => widest(rows.iter()),
        };
        after.push(section(out, title, rows, beside, width));
    }

    let mut commands: Vec<&Command> = built
        .get_subcommands()
        .filter(|sub| !sub.is_hide_set())
        .collect();
    commands.sort_by_key(|sub| sub.get_display_order());
    let row = |sub: &Command| Row {
        name: sub.get_name().to_string(),
        about: sub
            .get_about()
            .map(|about| about.to_string())
            .unwrap_or_default(),
        hints: Vec::new(),
        option: false,
    };
    let groups = root.map(|root| root.groups).unwrap_or_default();
    let mut grouped: Vec<(&str, Vec<Row>)> = groups
        .iter()
        .map(|(title, names)| {
            let rows = names
                .iter()
                .filter_map(|name| commands.iter().find(|sub| sub.get_name() == *name))
                .map(|sub| row(sub))
                .collect();
            (*title, rows)
        })
        .collect();
    let rest: Vec<Row> = commands
        .iter()
        .filter(|sub| {
            !groups
                .iter()
                .any(|(_, names)| names.contains(&sub.get_name()))
        })
        .map(|sub| row(sub))
        .collect();
    grouped.push(("Commands", rest));
    let beside = widest(grouped.iter().flat_map(|(_, rows)| rows));
    let mut listed: Vec<String> = grouped
        .iter()
        .filter(|(_, rows)| !rows.is_empty())
        .map(|(title, rows)| section(out, title, rows, beside, width))
        .collect();
    // The first command is read for its commands, which come first there.
    // Of any other, what it takes comes first.
    match root {
        Some(_) => {
            sections.append(&mut listed);
            sections.append(&mut after);
        }
        None => {
            sections.append(&mut after);
            sections.append(&mut listed);
        }
    }

    for (title, said) in root.map(|root| root.closing).unwrap_or_default() {
        let rows: Vec<Row> = said
            .iter()
            .map(|(name, about)| Row {
                name: name.to_string(),
                about: about.to_string(),
                hints: Vec::new(),
                option: false,
            })
            .collect();
        sections.push(section(out, title, &rows, widest(rows.iter()), width));
    }
    sections.join("\n\n")
}

/// A heading: in capitals and faint, as the headers of a table are.
fn heading(out: &Out, title: &str) -> String {
    out.faint(&title.to_uppercase())
}

/// The longest name of `rows`.
fn widest<'a>(rows: impl Iterator<Item = &'a Row>) -> usize {
    rows.map(|row| out::width(&row.name)).max().unwrap_or(0)
}

/// Rows under a heading: each name `beside` wide, and what it does wrapped
/// beside it, with what else there is to know under that, faint.
fn section(out: &Out, title: &str, rows: &[Row], beside: usize, width: usize) -> String {
    let room = width
        .saturating_sub(INDENT.len() + beside + GAP.len())
        .max(NARROWEST);
    let mut lines = vec![heading(out, title)];
    for row in rows {
        let mut said = paragraphs(&row.about, room);
        for hint in &row.hints {
            said.extend(out::wrapped(hint, room).iter().map(|line| out.faint(line)));
        }
        let name = out::pad(&marked(out, &row.name), beside);
        let under = " ".repeat(beside);
        if said.is_empty() {
            said.push(String::new());
        }
        for (at, line) in said.iter().enumerate() {
            let first = if at == 0 { &name } else { &under };
            lines.push(format!("{INDENT}{first}{GAP}{line}").trim_end().to_string());
        }
    }
    lines.join("\n")
}

/// The row of an argument or an option.
fn row_of(arg: &Arg) -> Row {
    // clap says an option as `--channel <CHANNEL>` and a positional as
    // `<ADDRESS>` or `[FILE]...`. A short name is always in the same place,
    // so that the long names line up whether they have one or not.
    let name = match (arg.is_positional(), arg.get_short(), arg.get_long()) {
        (false, Some(short), Some(_)) => format!("-{short}, {arg}"),
        (false, None, Some(_)) => format!("    {arg}"),
        _ => arg.to_string(),
    };
    let about = match arg.get_id().as_str() {
        // clap says of its own that `--help` says more than `-h`, which is
        // not so here
        "help" => "Print help".to_string(),
        _ => arg
            .get_long_help()
            .or_else(|| arg.get_help())
            .map(|help| help.to_string())
            .unwrap_or_default(),
    };
    let (about, lifted) = lifted(&about);
    // what clap knows is said as clap knows it, and what the text says in
    // brackets is said where clap knows nothing of that kind
    let mut hints = known(arg);
    for (hint, value) in lifted {
        if !hints.iter().any(|(held, _)| *held == hint) {
            hints.push((hint, value));
        }
    }
    hints.sort_by_key(|(hint, _)| *hint);
    Row {
        name,
        about,
        hints: hints
            .into_iter()
            .map(|(hint, value)| format!("{}: {value}", hint.said()))
            .collect(),
        option: !arg.is_positional(),
    }
}

/// What clap knows of an option that its help says in brackets: its default,
/// the environment variable it is read from, and the values it may have.
/// Each is left out where the option says to hide it, as clap leaves it out.
fn known(arg: &Arg) -> Vec<(Hint, String)> {
    let mut hints = Vec::new();
    if arg.get_action().takes_values()
        && !arg.is_hide_default_value_set()
        && !arg.get_default_values().is_empty()
    {
        let values: Vec<String> = arg
            .get_default_values()
            .iter()
            .map(|value| value.to_string_lossy().into_owned())
            .collect();
        hints.push((Hint::Default, values.join(" ")));
    }
    if let Some(name) = arg.get_env().filter(|_| !arg.is_hide_env_set()) {
        let name = name.to_string_lossy();
        let value = std::env::var_os(&*name).filter(|_| !arg.is_hide_env_values_set());
        hints.push((
            Hint::Env,
            match value {
                Some(value) => format!("{name}={}", value.to_string_lossy()),
                None => name.into_owned(),
            },
        ));
    }
    if arg.get_action().takes_values() && !arg.is_hide_possible_values_set() {
        let values: Vec<String> = arg
            .get_possible_values()
            .iter()
            .filter(|value| !value.is_hide_set())
            .map(|value| value.get_name().to_string())
            .collect();
        if !values.is_empty() {
            hints.push((Hint::Values, values.join(", ")));
        }
    }
    hints
}

/// `text` without what it says in brackets as clap would, `[default: …]`,
/// `[env: …]` and `[possible values: …]`, and what they said. A sentence
/// that went on after one goes on where it was: `on [default: all]. More`
/// is `on. More`.
fn lifted(text: &str) -> (String, Vec<(Hint, String)>) {
    let mut text = text.to_string();
    let mut hints = Vec::new();
    loop {
        let found = Hint::ALL
            .iter()
            .filter_map(|(hint, _, opens)| Some((text.find(opens)?, *hint, opens.len())))
            .min_by_key(|(at, ..)| *at);
        let Some((at, hint, opens)) = found else {
            break;
        };
        let Some(closes) = text[at..].find(']').map(|closes| at + closes) else {
            break;
        };
        let value: Vec<&str> = text[at + opens..closes].split_whitespace().collect();
        hints.push((hint, value.join(" ")));
        text = format!("{}{}", text[..at].trim_end(), &text[closes + 1..]);
    }
    (text.trim().to_string(), hints)
}

/// Text as the lines it is read as, none longer than `width`: each paragraph
/// is wrapped, the empty line between two is kept, and a line that is set in
/// from the edge, as an example or a row of a list is, is left as it is.
fn paragraphs(text: &str, width: usize) -> Vec<String> {
    fn wrap(prose: &mut String, lines: &mut Vec<String>, width: usize) {
        lines.extend(out::wrapped(prose, width));
        prose.clear();
    }
    let mut lines: Vec<String> = Vec::new();
    let mut prose = String::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            wrap(&mut prose, &mut lines, width);
            if lines.last().is_some_and(|last| !last.is_empty()) {
                lines.push(String::new());
            }
        } else if line.starts_with(' ') {
            wrap(&mut prose, &mut lines, width);
            lines.push(line.trim_end().to_string());
        } else {
            prose.push(' ');
            prose.push_str(line);
        }
    }
    wrap(&mut prose, &mut lines, width);
    while lines.last().is_some_and(|last| last.is_empty()) {
        lines.pop();
    }
    lines
}

/// A line of usage, or what names a row, with what is typed as it is bold
/// and what stands for something to be given faint: all that is within
/// `<…>` or `[…]`, and what says there may be more, `...`.
fn marked(out: &Out, text: &str) -> String {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Typed,
        Given,
        Between,
    }
    let style = |kind: Kind, run: &str| match kind {
        Kind::Typed => out.name(run),
        Kind::Given => out.faint(run),
        Kind::Between => run.to_string(),
    };
    let mut said = String::new();
    let mut run = String::new();
    let mut of = Kind::Between;
    let mut depth = 0usize;
    for c in text.chars() {
        if matches!(c, '<' | '[') {
            depth += 1;
        }
        let kind = match c {
            _ if depth > 0 => Kind::Given,
            ' ' | ',' => Kind::Between,
            c if c.is_alphanumeric() || matches!(c, '-' | '_') => Kind::Typed,
            _ => Kind::Given,
        };
        if matches!(c, '>' | ']') {
            depth = depth.saturating_sub(1);
        }
        if kind != of {
            said.push_str(&style(of, &run));
            run.clear();
            of = kind;
        }
        run.push(c);
    }
    said.push_str(&style(of, &run));
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::ArgAction;

    const ROOT: Root<'static> = Root {
        groups: &[("Work with repositories", &["repo"])],
        closing: &[("Exit status", &[("0", "it was done"), ("1", "it was not")])],
    };

    /// A command of three levels, with one of each thing help says.
    fn tool() -> Command {
        let add = Command::new("add")
            .about("Add a repository")
            .long_about(
                "Add a repository.\n\nIt is looked up each time it is used, so that what follows it is found again where it has moved to.\n\n  tool repo add a.example/main\n  tool repo add file:///srv/main",
            )
            .arg(
                Arg::new("address")
                    .required(true)
                    .value_name("ADDRESS")
                    .help("Where the repository is, said at enough length that it is wrapped"),
            )
            .arg(
                Arg::new("channel")
                    .short('c')
                    .long("channel")
                    .required(true)
                    .value_name("CHANNEL")
                    .action(ArgAction::Append)
                    .help("Channels to install from"),
            )
            .arg(
                Arg::new("priority")
                    .long("priority")
                    .value_name("PRIORITY")
                    .default_value("0")
                    .help("Priority among them [default: 0]"),
            )
            .arg(
                Arg::new("os")
                    .long("os")
                    .value_name("OS")
                    .value_parser(["linux", "darwin"])
                    .env("TOOL_TEST_OS")
                    .help("Operating system [default: this machine's]")
                    .long_help(
                        "Operating system [default: this machine's]. One of them.\n\nA package is for one, and a tree is of one.",
                    ),
            )
            .arg(
                Arg::new("quiet")
                    .long("quiet")
                    .value_name("QUIET")
                    .default_value("no")
                    .hide_default_value(true)
                    .help("Say less [possible values: yes, no]"),
            )
            .arg(Arg::new("secret").long("secret").hide(true).help("Not said"));
        Command::new("tool")
            .about("Does things")
            .arg(
                Arg::new("verbose")
                    .short('v')
                    .long("verbose")
                    .action(ArgAction::Count)
                    .global(true)
                    .help_heading("Global Options")
                    .help("Say more"),
            )
            .subcommand(
                Command::new("repo")
                    .about("Manage repositories")
                    .subcommand_required(true)
                    .subcommand(add)
                    .subcommand(Command::new("drop").about("Drop one").hide(true)),
            )
            .subcommand(Command::new("version").about("Print the version"))
    }

    /// The help of the command that `path` leads to, as clap prints it.
    fn help(path: &[&str], out: &Out, width: usize) -> String {
        let mut command = given(tool(), out, width, &ROOT);
        let mut at = &mut command;
        for name in path {
            at = at.find_subcommand_mut(name).unwrap();
        }
        at.render_help().ansi().to_string()
    }

    fn plain() -> Out {
        Out::of(true, false, true)
    }

    #[test]
    fn help_is_sections_under_headings_with_what_a_thing_does_beside_it() {
        assert_eq!(
            help(&["repo", "add"], &plain(), 60),
            "\
Add a repository.

It is looked up each time it is used, so that what follows
it is found again where it has moved to.

  tool repo add a.example/main
  tool repo add file:///srv/main

USAGE
  tool repo add [OPTIONS] --channel <CHANNEL> <ADDRESS>

ARGUMENTS
  <ADDRESS>   Where the repository is, said at enough length
              that it is wrapped

OPTIONS
  -c, --channel <CHANNEL>     Channels to install from
      --priority <PRIORITY>   Priority among them
                              default: 0
      --os <OS>               Operating system. One of them.

                              A package is for one, and a
                              tree is of one.
                              default: this machine's
                              env: TOOL_TEST_OS
                              values: linux, darwin
      --quiet <QUIET>         Say less
                              values: yes, no
  -h, --help                  Print help

GLOBAL OPTIONS
  -v, --verbose...            Say more
"
        );
    }

    #[test]
    fn the_first_command_lists_its_commands_in_groups_and_ends_with_what_it_is_given() {
        assert_eq!(
            help(&[], &plain(), 60),
            "\
Does things

USAGE
  tool [OPTIONS] [COMMAND]

WORK WITH REPOSITORIES
  repo      Manage repositories

COMMANDS
  version   Print the version
  help      Print this message or the help of the given
            subcommand(s)

OPTIONS
  -v, --verbose...   Say more
  -h, --help         Print help

EXIT STATUS
  0   it was done
  1   it was not
"
        );
    }

    #[test]
    fn a_command_between_says_its_whole_name_and_hides_what_is_hidden() {
        assert_eq!(
            help(&["repo"], &plain(), 60),
            "\
Manage repositories

USAGE
  tool repo [OPTIONS] <COMMAND>

OPTIONS
  -h, --help         Print help

GLOBAL OPTIONS
  -v, --verbose...   Say more

COMMANDS
  add    Add a repository
  help   Print this message or the help of the given
         subcommand(s)
"
        );
    }

    #[test]
    fn with_color_the_text_is_the_same_and_styled() {
        for path in [&[][..], &["repo"], &["repo", "add"]] {
            let colored = help(path, &Out::of(true, true, true), 60);
            assert!(colored.contains('\u{1b}'), "{colored}");
            let seen: String = clap::builder::StyledStr::from(colored).to_string();
            assert_eq!(seen, help(path, &plain(), 60));
            // and to a pipe nothing styles it, with color or without
            let piped = help(path, &Out::of(false, true, true), 60);
            assert_eq!(piped, help(path, &plain(), 60));
        }
    }

    #[test]
    fn what_is_typed_is_told_from_what_is_given() {
        // what is bold is said here as `*{…}`, and what is faint as `_{…}`
        let colored = Out::of(true, true, true);
        let seen = |text: &str| {
            let (bold, faint) = (colored.name("\u{0}"), colored.faint("\u{0}"));
            let (bold, closes) = bold.split_once('\u{0}').unwrap();
            let (faint, _) = faint.split_once('\u{0}').unwrap();
            marked(&colored, text)
                .replace(bold, "*{")
                .replace(faint, "_{")
                .replace(closes, "}")
        };
        assert_eq!(
            seen("tool repo add [OPTIONS] --channel <CHANNEL> <ADDRESS>"),
            "*{tool} *{repo} *{add} _{[OPTIONS]} *{--channel} _{<CHANNEL>} _{<ADDRESS>}"
        );
        assert_eq!(
            seen("-c, --channel <CHANNEL>"),
            "*{-c}, *{--channel} _{<CHANNEL>}"
        );
        assert_eq!(
            seen("    --offline[=<BOOL>]"),
            "    *{--offline}_{[=<BOOL>]}"
        );
        assert_eq!(seen("-v, --verbose..."), "*{-v}, *{--verbose}_{...}");
        assert_eq!(
            seen("<ADDRESS | PUBLISHER/NAME>"),
            "_{<ADDRESS | PUBLISHER/NAME>}"
        );
        assert_eq!(seen("[FILE]..."), "_{[FILE]...}");
    }

    #[test]
    fn what_is_in_brackets_is_lifted_from_the_text() {
        assert_eq!(
            lifted("Platforms to act on [default: every platform]. May be given more than once"),
            (
                "Platforms to act on. May be given more than once".to_string(),
                vec![(Hint::Default, "every platform".to_string())]
            )
        );
        let (text, hints) = lifted("Mode [default: auto] [env: MODE] [possible values: a, b]");
        assert_eq!(text, "Mode");
        assert_eq!(hints.len(), 3);
        // what is in other brackets is what the text says
        assert_eq!(lifted("Keep [COUNT] of them").0, "Keep [COUNT] of them");
    }

    #[test]
    fn help_is_as_wide_as_it_is_told_to_be() {
        for width in [60, 80, 100] {
            let said = help(&["repo", "add"], &plain(), width);
            assert!(
                said.lines().all(|line| line.chars().count() <= width),
                "{said}"
            );
        }
        // and what is wrapped is wrapped beside the name, never under it
        let said = help(&["repo", "add"], &plain(), 50);
        let column = "  <ADDRESS>   ".len();
        let under: Vec<&str> = said
            .lines()
            .skip_while(|line| *line != "ARGUMENTS")
            .skip(2)
            .take_while(|line| !line.is_empty())
            .collect();
        assert!(!under.is_empty(), "{said}");
        for line in under {
            assert!(line.starts_with(&" ".repeat(column)), "{said}");
        }
    }
}
