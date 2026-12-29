//! The properties of a Treefile, as options of the command that takes it.
//!
//! A Treefile says what properties it takes, and each is an option of
//! `ops apply`, `ops plan apply` and `ops tree upgrade` for that Treefile:
//! `--channel beta`. So the Treefile is read before the command line is, to
//! know what the command line may say.

use clap::{Arg, ArgAction, ArgMatches, Command};
use orbital::engine::{Property, PropertyKind, Treefile};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// The commands that take a Treefile, each as the names that lead to it.
const TAKING: [&[&str]; 3] = [&["apply"], &["plan", "apply"], &["tree", "upgrade"]];
/// What an option of a property is kept under, before its name.
const ID: &str = "property:";
/// The heading the options are listed under.
const HEADING: &str = "Treefile Properties";

/// What was read from standard input, kept as a file for as long as ops
/// runs: a Treefile that is given there is read once, and evaluated more
/// than once.
static FROM_STDIN: OnceLock<Option<(tempfile::TempDir, PathBuf)>> = OnceLock::new();

/// The file a Treefile is in: `file`, or what was on standard input for `-`.
pub fn path_of(file: &Path) -> std::io::Result<PathBuf> {
    if file.as_os_str() != "-" {
        return Ok(file.to_path_buf());
    }
    let kept = FROM_STDIN.get_or_init(|| {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).ok()?;
        let kept = tempfile::tempdir().ok()?;
        let path = kept.path().join("Treefile");
        std::fs::write(&path, text).ok()?;
        Some((kept, path))
    });
    match kept {
        Some((_, path)) => Ok(path.clone()),
        None => Err(std::io::Error::other(
            "the Treefile could not be read from standard input",
        )),
    }
}

/// The matches of the command that takes a Treefile, if that is the command
/// that was given, with the names that lead to it.
fn taking(matches: &ArgMatches) -> Option<(&'static [&'static str], &ArgMatches)> {
    TAKING.iter().find_map(|names| {
        let mut at = matches;
        for name in *names {
            let (found, of) = at.subcommand()?;
            if found != *name {
                return None;
            }
            at = of;
        }
        Some((*names, at))
    })
}

/// The Treefile the command names, if it names one.
fn file_of(matches: &ArgMatches) -> Option<PathBuf> {
    matches
        .try_get_one::<PathBuf>("file")
        .ok()
        .flatten()
        .cloned()
}

/// The Treefile the tree keeps, for a command that names none: the tree is
/// the one that was named, or the one ops is in, or the current one.
fn kept_of(matches: &ArgMatches) -> Option<PathBuf> {
    let named = matches.try_get_one::<PathBuf>("tree").ok().flatten();
    let open = match named {
        Some(path) => orbital::engine::Orbital::at(path),
        None => orbital::engine::Orbital::for_program(),
    };
    let kept = open
        .root()
        .ok()?
        .join(orbital::tree::DATA_DIR)
        .join(orbital::tree::TREEFILE);
    kept.is_file().then_some(kept)
}

/// The option a property is.
fn option(property: &Property) -> Arg {
    let mut about = property.about.clone().unwrap_or_default();
    if let Some(default) = property.default.as_deref().filter(|_| !property.sensitive) {
        about = format!("{about} [default: {default}]");
    }
    // clap keeps the names for as long as the command is, which is as
    // long as ops runs
    let id: &'static str = Box::leak(format!("{ID}{}", property.name).into_boxed_str());
    let long: &'static str = Box::leak(property.name.clone().into_boxed_str());
    let arg = Arg::new(id)
        .long(long)
        .help(about.trim().to_string())
        .help_heading(HEADING)
        .action(ArgAction::Set);
    match property.kind {
        // said alone, it is true
        PropertyKind::Boolean => arg
            .value_name("BOOL")
            .num_args(0..=1)
            .require_equals(true)
            .default_missing_value("true"),
        PropertyKind::Int => arg.value_name("INT"),
        PropertyKind::Float => arg.value_name("NUMBER"),
        PropertyKind::String | PropertyKind::Unknown => arg.value_name("VALUE"),
    }
}

/// Every long name the command that `names` lead to already has: its own,
/// and those every command has.
fn taken(command: &Command, names: &[&str]) -> Vec<String> {
    let mut longs: Vec<String> = vec!["help".to_string(), "version".to_string()];
    let mut at = command;
    let own = |at: &Command, global: bool| -> Vec<String> {
        at.get_arguments()
            .filter(|arg| !global || arg.is_global_set())
            .flat_map(|arg| {
                arg.get_long()
                    .into_iter()
                    .chain(arg.get_all_aliases().into_iter().flatten())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    longs.extend(own(at, true));
    for (index, name) in names.iter().enumerate() {
        let Some(next) = at.find_subcommand(name) else {
            break;
        };
        at = next;
        longs.extend(own(at, index + 1 < names.len()));
    }
    longs
}

/// `command` with an option for each property of the Treefile that
/// `arguments` name, where they are a command that takes one.
///
/// A Treefile that cannot be read adds nothing here: the command says why
/// when it reads it.
pub fn with_options(command: Command, arguments: &[OsString]) -> (Command, Option<String>) {
    // Read once without the options, to find which Treefile: what is not
    // known yet is passed over.
    // Asking for help is asking of this command too, and is left out so
    // that it is read as the command it asks about.
    let asked = arguments
        .iter()
        .filter(|argument| !matches!(argument.to_str(), Some("--help" | "-h")));
    let Ok(lenient) = command
        .clone()
        .ignore_errors(true)
        .try_get_matches_from(asked)
    else {
        return (command, None);
    };
    let Some((names, matches)) = taking(&lenient) else {
        return (command, None);
    };
    // A value of an option that is not known yet may have been taken for
    // the file: one that is no file is not it. With none named, the
    // Treefile is the one the tree keeps, and `tree upgrade` has its own
    // default.
    let named = file_of(matches).filter(|file| file.as_os_str() == "-" || file.is_file());
    let file = match (named, names) {
        (Some(file), _) => path_of(&file).ok(),
        (None, ["tree", "upgrade"]) => Some(PathBuf::from("Treefile")),
        (None, _) => kept_of(&lenient),
    };
    let Some(path) = file else {
        return (command, None);
    };
    let Ok(properties) = Treefile::properties(&path) else {
        return (command, None);
    };
    if properties.is_empty() {
        return (command, None);
    }
    let taken = taken(&command, names);
    if let Some(property) = properties.iter().find(|one| taken.contains(&one.name)) {
        let conflict = format!(
            "the Treefile's property `{}` has the same name as the option --{} of `ops {}`: rename it, or give it another name with @Flag",
            property.name,
            property.name,
            names.join(" ")
        );
        return (command, Some(conflict));
    }
    let add = |mut at: Command| -> Command {
        for property in &properties {
            at = at.arg(option(property));
        }
        at
    };
    let command = match names {
        [one] => command.mut_subcommand(one, add),
        [first, second] => command.mut_subcommand(first, |inner| inner.mut_subcommand(second, add)),
        _ => command,
    };
    (command, None)
}

/// The values of the properties that were given on the command line.
pub fn values(matches: &ArgMatches) -> BTreeMap<String, String> {
    let Some((_, matches)) = taking(matches) else {
        return BTreeMap::new();
    };
    matches
        .ids()
        .filter_map(|id| {
            let name = id.as_str().strip_prefix(ID)?;
            let value = matches.try_get_one::<String>(id.as_str()).ok().flatten()?;
            Some((name.to_string(), value.clone()))
        })
        .collect()
}
