//! Where this crate uses Pkl: the modules that an Opkgfile and a Treefile
//! amend, and the evaluation of a file against them. Nothing else in the
//! crate calls the evaluator.
//!
//! Pkl is evaluated in process, by `pklr`: no `pkl` has to be installed.

use crate::{Error, Result};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

/// The scheme the modules are served under: a file starts with
/// `amends "orbital:/opkg.pkl"`.
const SCHEME: &str = "orbital";

/// The modules, by the path each is served at.
const MODULES: [(&str, &str); 5] = [
    ("/opkg.pkl", include_str!("../schema/opkg.pkl")),
    ("/treefile.pkl", include_str!("../schema/treefile.pkl")),
    ("/action.pkl", include_str!("../schema/action.pkl")),
    ("/platform.pkl", include_str!("../schema/platform.pkl")),
    (
        "/requirement.pkl",
        include_str!("../schema/requirement.pkl"),
    ),
];

/// What a file is evaluated with. The default lets a file read nothing.
#[derive(Clone, Debug, Default)]
pub(crate) struct Options {
    /// What the file is, for what is said when it cannot be evaluated: "the
    /// Opkgfile".
    pub what: &'static str,
    /// What `read` may name, by scheme: `env:`, `prop:`, `file:`. With none,
    /// a file reads nothing.
    pub resources: Vec<&'static str>,
    /// What `read("env:NAME")` gives: exactly this, whatever the process's
    /// own is.
    pub environment: BTreeMap<String, String>,
    /// What `read("prop:name")` gives.
    pub properties: Vec<(String, String)>,
    /// Whether the file is one written here, around the one that is meant:
    /// where in it an error is is then not said, since it is no file of
    /// anyone's. A place in what it imports is said still.
    pub written_here: bool,
    /// For a file that was written here from another, a template say: for
    /// each of its lines, the line of what it was written from, or 0. An
    /// error in it is then said with that line.
    pub lines: Option<Vec<usize>>,
    /// Whether the file may import no file but itself: Pkl's own modules,
    /// and nothing of the machine's. Otherwise it may import files, and the
    /// modules here.
    pub alone: bool,
}

/// Evaluate the Pkl file at `path`, and give what it evaluates to as JSON.
///
/// A file may import the modules here, Pkl's own and files: nothing is
/// fetched. It reads what the options allow and nothing else.
///
/// # Errors
///
/// [`Error::Pkl`] when the file cannot be evaluated.
pub(crate) fn evaluate(path: &Path, options: Options) -> Result<Value> {
    let reader = |uri: &str| -> pklr::Result<Option<String>> {
        Ok(uri
            .strip_prefix(SCHEME)
            .and_then(|rest| rest.strip_prefix(':'))
            .and_then(|path| MODULES.iter().find(|(served, _)| *served == path))
            .map(|(_, source)| source.to_string()))
    };
    // What `read` may name is stated here, and not left to how the evaluator
    // is built. With nothing to allow, it is a scheme that nothing has.
    let resources: Vec<String> = match options.resources.is_empty() {
        true => vec!["nothing:".to_string()],
        false => options.resources.iter().map(ToString::to_string).collect(),
    };
    pklr::EvaluatorBuilder::new()
        .module_reader(SCHEME, reader)
        .allowed_modules(match options.alone {
            false => ["orbital:", "pkl:", "file:"].map(String::from).to_vec(),
            true => beside(path),
        })
        .allowed_resources(resources)
        .environment_variables(options.environment)
        .external_properties(options.properties)
        .eval_to_json(path)
        .map_err(|err| {
            Error::Pkl(format!(
                "{} cannot be evaluated: {}",
                options.what,
                said(
                    &err,
                    options.written_here.then_some(path),
                    options.lines.as_deref()
                )
            ))
        })
}

/// The modules a file may import that may import no file but itself: what
/// is in the directory it is in, which is one that was made for it and has
/// nothing else. Pkl's own modules are allowed whatever is said.
fn beside(path: &Path) -> Vec<String> {
    let Some(dir) = path.parent() else {
        return Vec::new();
    };
    // the directory as it is named, and as it is found: on a Mac the two
    // are not the same for a temporary one
    let mut dirs = vec![dir.to_path_buf()];
    if let Ok(found) = std::fs::canonicalize(dir) {
        dirs.push(found);
    }
    dirs.iter()
        .map(|dir| {
            // a pattern is a regular expression: whatever is not a letter,
            // a digit or a `/` is any one character
            let plain: String = dir
                .to_string_lossy()
                .chars()
                .map(|c| match c.is_ascii_alphanumeric() || c == '/' {
                    true => c,
                    false => '.',
                })
                .collect();
            format!("file://{plain}/")
        })
        .collect()
}

/// What an evaluator's error says, and where in which file it is, when the
/// evaluator knows: `message (Treefile, line 12, column 3)`.
///
/// - Where the file is one that was written here, `unplaced`, a place in it
///   is not said: it is no file of anyone's.
/// - Unless `lines` says, for each of its lines, the line of what it was
///   written from: then that line is said, `message (line 12)`.
fn said(err: &pklr::Error, unplaced: Option<&Path>, lines: Option<&[usize]>) -> String {
    let written_here = |name: &str| {
        let path = name.strip_prefix("file://").unwrap_or(name);
        unplaced.is_some_and(|file| file == Path::new(path))
    };
    // the file's own name is enough: the whole of a path to it says no more
    let named = |name: &str| name.rsplit('/').next().unwrap_or(name).to_string();
    let (message, place): (String, Option<(&str, usize, usize)>) = match err {
        pklr::Error::Eval(failed) => (
            failed.message().to_string(),
            failed
                .source_name()
                .zip(failed.line_column())
                .map(|(name, (line, column))| (name, line, column)),
        ),
        pklr::Error::Lex {
            source_name,
            offset,
            message,
        }
        | pklr::Error::Parse {
            source_name,
            offset,
            message,
        } => {
            // these have the place as a count of bytes: the line is found in
            // the file, where it is one that can be read
            let path = source_name.strip_prefix("file://").unwrap_or(source_name);
            let place = std::fs::read_to_string(path).ok().and_then(|text| {
                let before = text.get(..*offset)?;
                let start = before.rfind('\n').map_or(0, |newline| newline + 1);
                Some((
                    before.matches('\n').count() + 1,
                    before[start..].chars().count() + 1,
                ))
            });
            match place {
                Some((line, column)) => (message.clone(), Some((source_name, line, column))),
                None => return format!("{message} ({})", named(source_name)),
            }
        }
        other => return other.to_string(),
    };
    match place {
        Some((name, line, _)) if written_here(name) => {
            let from = lines
                .and_then(|lines| lines.get(line.checked_sub(1)?))
                .filter(|from| **from > 0);
            match from {
                Some(from) => format!("{message} (line {from})"),
                None => message,
            }
        }
        Some((name, line, column)) => {
            format!("{message} ({}, line {line}, column {column})", named(name))
        }
        None => message,
    }
}
