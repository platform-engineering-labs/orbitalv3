//! `ops`: the command line of Orbital.
//!
//! It is the engine, asked from a terminal: what it is asked is parsed here,
//! done by [`orbital::engine`], and said back as text for a person or, with
//! `--json`, as JSON for a program.

mod cli;
mod commands;
mod out;
mod progress;
mod prompt;
// Not asked for by a command yet: `ops tree upgrade` is to come.
#[allow(dead_code)]
mod v2;

use std::process::ExitCode;

/// What went wrong, as a command says it.
#[derive(Debug)]
pub enum Failure {
    /// The engine said so.
    Orbital(orbital::Error),
    /// What was asked cannot be done as it was asked.
    Usage(String),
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
            Failure::Orbital(error) => pelz::Code::code(error),
            Failure::Usage(_) => "usage",
            Failure::Declined => "declined",
            Failure::Found => "found",
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Orbital(error) => error.fmt(f),
            Failure::Usage(why) => f.write_str(why),
            Failure::Declined => f.write_str("cancelled: no changes were made"),
            Failure::Found => Ok(()),
        }
    }
}

pub type Result<T> = std::result::Result<T, Failure>;

/// What is logged goes to standard error, with how much of it `-v` says.
struct Logger(log::LevelFilter);

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= self.0
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!(
                "{}: {}",
                record.level().as_str().to_lowercase(),
                record.args()
            );
        }
    }

    fn flush(&self) {}
}

fn main() -> ExitCode {
    use clap::{FromArgMatches, parser::ValueSource};
    let matches = cli::command().get_matches();
    let mut cli = match cli::Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    };
    cli.tree_was_said = matches.value_source("tree") == Some(ValueSource::CommandLine);
    let level = match cli.verbose {
        0 => log::LevelFilter::Warn,
        1 => log::LevelFilter::Info,
        _ => log::LevelFilter::Debug,
    };
    if log::set_boxed_logger(Box::new(Logger(level))).is_ok() {
        log::set_max_level(level);
    }
    let out = out::Out::new(cli.json);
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
