//! `ops`: the command line of Orbital.
//!
//! It is the engine, asked from a terminal: what it is asked is parsed here,
//! done by [`orbital::engine`], and said back as text for a person or, with
//! `--json`, as JSON for a program.

mod cli;
mod commands;
mod help;
mod out;
mod progress;
mod prompt;
mod properties;
mod v2;

use std::process::ExitCode;

/// What went wrong, as a command says it.
#[derive(Debug)]
pub enum Failure {
    /// The engine said so.
    Orbital(orbital::Error),
    /// The engine said so, and the command knows what is to be done about
    /// it here.
    Hinted(orbital::Error, String),
    /// What was asked cannot be done as it was asked.
    Usage(String),
    /// The same, with what to do about it said apart.
    Advised(String, String),
    /// An error of the engine that the engine kept, as a refresh keeps why
    /// a repository could not be refreshed: it is said as that error is,
    /// with its code, what it says, and what is to be done about it.
    Met {
        code: &'static str,
        message: String,
        hint: Option<String>,
    },
    /// The user was asked, and said no.
    Declined,
    /// What a command looked for is not as it should be, and the command
    /// has said what it found: nothing more is said.
    Found,
}

impl From<orbital::Error> for Failure {
    fn from(error: orbital::Error) -> Failure {
        Failure::Orbital(error)
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Failure {
        Failure::Orbital(error.into())
    }
}

impl Failure {
    /// The code of the error, which a program reads.
    pub fn code(&self) -> &'static str {
        match self {
            Failure::Orbital(error) | Failure::Hinted(error, _) => pelz::Code::code(error),
            Failure::Met { code, .. } => code,
            Failure::Usage(_) | Failure::Advised(..) => "usage",
            Failure::Declined => "declined",
            Failure::Found => "found",
        }
    }
}

impl Failure {
    /// What to do about it, where there is something: what `ops` has to
    /// say of it, which names its own commands, or else what the engine
    /// says.
    pub fn hint(&self) -> Option<String> {
        match self {
            Failure::Advised(_, hint) | Failure::Hinted(_, hint) => Some(hint.clone()),
            Failure::Orbital(error) => Failure::hint_of(error),
            Failure::Met { hint, .. } => hint.clone(),
            _ => None,
        }
    }

    /// What `ops` says is to be done about an error of the engine: its own
    /// commands where it has them, or else what the engine says.
    pub fn hint_of(error: &orbital::Error) -> Option<String> {
        use orbital::Error;
        match error {
            Error::NoIntent(_) => Some(
                "give the path of a Treefile, as in `ops apply Treefile`: what it says is recorded as the tree's intent"
                    .to_string(),
            ),
            Error::NotReplayable(_) => Some(
                "give the Treefile again with the new values, as in `ops apply Treefile --name value`"
                    .to_string(),
            ),
            Error::UnfinishedTransaction(id) => Some(format!(
                "finish it with `ops transaction retry {id}`, or close it with `ops transaction abandon {id}`"
            )),
            Error::Frozen(name) => {
                Some(format!("thaw it first, with `ops thaw {name}`"))
            }
            Error::TrustLookup(..) => Some(
                "to use the keys the tree already has, run it again with `--security offline`"
                    .to_string(),
            ),
            Error::NoTrust(_) => Some(
                "run `ops refresh --security default` once to fetch the publisher's keys"
                    .to_string(),
            ),
            Error::NoTree(_) => Some(
                "create one with `ops tree init`, register one with `ops tree add`, or name one with `--tree`"
                    .to_string(),
            ),
            Error::Unsolvable { .. } => Some(
                "run `ops refresh`, then `ops status <package>` to see what is available"
                    .to_string(),
            ),
            Error::NoSuchPackage(_) => Some(
                "run `ops refresh` if it was published recently, and check `ops repo list`"
                    .to_string(),
            ),
            error => error.hint().map(str::to_string),
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Orbital(error) | Failure::Hinted(error, _) => error.fmt(f),
            Failure::Usage(why) | Failure::Advised(why, _) => f.write_str(why),
            Failure::Met { message, .. } => f.write_str(message),
            Failure::Declined => f.write_str("cancelled: no changes were made"),
            Failure::Found => Ok(()),
        }
    }
}

pub type Result<T> = std::result::Result<T, Failure>;

/// What is logged goes to standard error, with how much of it `-v` says, as
/// a warning or an error of a command is said.
struct Logger(log::LevelFilter, out::Out);

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= self.0
    }

    fn log(&self, record: &log::Record<'_>) {
        // A repository that could not be refreshed is said by the command,
        // which has the error and so what to do about it: the engine's own
        // line for it would say it twice.
        let said_by_command = record.level() == log::Level::Warn
            && record.args().to_string().starts_with("failed to refresh ");
        if self.enabled(record.metadata()) && !said_by_command {
            progress::line(&self.1.logged(record.level(), &record.args().to_string()));
        }
    }

    fn flush(&self) {}
}

fn main() -> ExitCode {
    use clap::{FromArgMatches, parser::ValueSource};
    // A Treefile's properties are options of the command that takes it, so
    // it is read before the command line is.
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let (command, conflict) = properties::with_options(cli::command(), &arguments);
    // Help is rendered once the command is whole, so that it has them too.
    let command = help::given(command, &out::Out::new(false), help::width(), &cli::HELP);
    let matches = command.get_matches_from(&arguments);
    let mut cli = match cli::Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    };
    cli.tree_was_said = matches.value_source("tree") == Some(ValueSource::CommandLine);
    cli.properties = properties::values(&matches);
    cli.property_conflict = conflict;
    let level = match cli.verbose {
        0 => log::LevelFilter::Warn,
        1 => log::LevelFilter::Info,
        _ => log::LevelFilter::Debug,
    };
    let out = out::Out::new(cli.json);
    if log::set_boxed_logger(Box::new(Logger(level, out))).is_ok() {
        log::set_max_level(level);
    }
    match commands::run(&cli, &out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Declined) => {
            out.failed(&Failure::Declined);
            ExitCode::from(2)
        }
        // what was found was said by the command, as it says what it finds
        Err(Failure::Found) => ExitCode::FAILURE,
        Err(failure) => {
            out.failed(&failure);
            ExitCode::FAILURE
        }
    }
}
