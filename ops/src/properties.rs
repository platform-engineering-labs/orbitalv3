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
const TAKING: [&[&str]; 5] = [
    &["apply"],
    &["plan", "apply"],
    &["tree", "upgrade"],
    &["configure"],
    &["plan", "configure"],
];
/// Those of them that configure a tree, and take only the properties that
/// are given then: the ones a Treefile marks `@Runtime`.
const CONFIGURING: [&[&str]; 2] = [&["configure"], &["plan", "configure"]];
/// What an option of a property is kept under, before its name.
const ID: &str = "property:";
/// The heading the options are listed under.
const HEADING: &str = "Treefile Properties";

/// What was read from standard input: a Treefile that is given there is
/// read once, and evaluated more than once.
static FROM_STDIN: OnceLock<Option<String>> = OnceLock::new();

/// A Treefile as a file: the one that was named, or what was on standard
/// input, kept as a file for as long as this is.
#[derive(Debug)]
pub struct Source {
    path: PathBuf,
    _kept: Option<tempfile::TempDir>,
}

impl Source {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Read standard input whole, and put what was read back on it.
///
/// ops may run itself again under `sudo` for a tree that root owns, and
/// what runs again reads the Treefile itself: it is given the same standard
/// input, which by then would have nothing left on it. So what was read is
/// written to a file with no name and that file is made standard input, at
/// its start. Whatever is run from here on reads the same Treefile there.
fn read_stdin() -> Option<String> {
    use std::io::{Read, Seek, Write};
    use std::os::fd::AsRawFd;
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).ok()?;
    if let Ok(mut again) = tempfile::tempfile()
        && again.write_all(text.as_bytes()).is_ok()
        && again.rewind().is_ok()
    {
        // SAFETY: both are open file descriptors of this process, and
        // nothing else is reading standard input: it was just read to its
        // end. Where it fails standard input is as it was, at its end.
        unsafe {
            libc::dup2(again.as_raw_fd(), 0);
        }
    }
    Some(text)
}

/// The file a Treefile is in: `file`, or what was on standard input for `-`.
pub fn path_of(file: &Path) -> std::io::Result<Source> {
    if file.as_os_str() != "-" {
        return Ok(Source {
            path: file.to_path_buf(),
            _kept: None,
        });
    }
    let Some(text) = FROM_STDIN.get_or_init(read_stdin) else {
        return Err(std::io::Error::other(
            "the Treefile could not be read from standard input",
        ));
    };
    let kept = tempfile::tempdir()?;
    let path = kept.path().join("Treefile");
    std::fs::write(&path, text)?;
    Ok(Source {
        path,
        _kept: Some(kept),
    })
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

/// The Treefiles the command names: those of `apply`, or the one of `tree
/// upgrade`.
fn files_of(matches: &ArgMatches) -> Vec<PathBuf> {
    let many = matches
        .try_get_many::<PathBuf>("files")
        .ok()
        .flatten()
        .map(|files| files.cloned().collect::<Vec<_>>());
    let one = matches
        .try_get_one::<PathBuf>("file")
        .ok()
        .flatten()
        .cloned();
    many.unwrap_or_default().into_iter().chain(one).collect()
}

/// The properties of the Treefiles the intent of the tree is from, for a
/// command that names no Treefile: the tree is the one that was named, or
/// the one ops is in, or the current one.
fn recorded_of(matches: &ArgMatches) -> Vec<Property> {
    let named = matches.try_get_one::<PathBuf>("tree").ok().flatten();
    let open = match named {
        Some(path) => orbital::engine::Orbital::at(path),
        None => orbital::engine::Orbital::for_program(),
    };
    match open.root() {
        Ok(root) => orbital::engine::recorded_properties(&root),
        Err(_) => Vec::new(),
    }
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
        PropertyKind::String | PropertyKind::Other => arg.value_name("VALUE"),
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
    // a file: one that is no file is not one. With none named, the
    // properties are those of the Treefiles the tree's intent is from.
    // Each property is an option once, as the first Treefile that has it
    // says it.
    let named: Vec<PathBuf> = files_of(matches)
        .into_iter()
        .filter(|file| file.as_os_str() == "-" || file.is_file())
        .collect();
    let mut properties: Vec<Property> = Vec::new();
    for file in &named {
        let Ok(source) = path_of(file) else {
            return (command, None);
        };
        let Ok(found) = Treefile::properties(source.path()) else {
            return (command, None);
        };
        for property in found {
            if !properties.iter().any(|held| held.name == property.name) {
                properties.push(property);
            }
        }
    }
    if named.is_empty() && names != ["tree", "upgrade"] {
        properties = recorded_of(&lenient);
    }
    if CONFIGURING.contains(&names) {
        properties.retain(|property| property.runtime);
    }
    properties.sort_by(|a, b| a.name.cmp(&b.name));
    // one that is no String, Int, Float or Boolean is given no value, and
    // is no option
    let properties: Vec<Property> = properties
        .into_iter()
        .filter(|property| property.kind != PropertyKind::Other)
        .collect();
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, Write};
    use std::os::fd::AsRawFd;

    /// What is run after standard input was read reads it again: as ops
    /// does when it runs itself under sudo.
    #[test]
    fn what_was_read_from_standard_input_is_there_for_what_runs_next() {
        // more than a pipe holds, so that it is a file and no pipe that is
        // put back
        let text = "amends \"orbital:/treefile.pkl\"\n".repeat(4096);
        let mut given = tempfile::tempfile().unwrap();
        given.write_all(text.as_bytes()).unwrap();
        given.rewind().unwrap();
        // SAFETY: both are open, and no other test reads standard input.
        unsafe {
            assert_eq!(libc::dup2(given.as_raw_fd(), 0), 0);
        }
        assert_eq!(read_stdin().as_deref(), Some(text.as_str()));
        // one that inherits standard input, as what is run again does
        let again = std::process::Command::new("cat")
            .stdin(std::process::Stdio::inherit())
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(again.stdout).unwrap(), text);
        // and once more: each that is run starts where the one before
        // left, so it is read once by whatever runs again
        let after = std::process::Command::new("cat")
            .stdin(std::process::Stdio::inherit())
            .output()
            .unwrap();
        assert_eq!(after.stdout, b"");
    }
}
