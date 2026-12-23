//! Where this crate uses Pkl: the modules that an Opkgfile, a tree's
//! `tree.pkl` and a Treefile amend, and the evaluation of a file against them. Nothing else
//! in the crate calls the evaluator.
//!
//! Pkl is evaluated in process, by `pklr`: no `pkl` has to be installed.

use crate::{Error, Result};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

/// The scheme the modules are served under: a file starts with
/// `amends "orbital:/opkg.pkl"`.
const SCHEME: &str = "orbital";

/// The modules, by the path each is served at.
const MODULES: [(&str, &str); 6] = [
    ("/opkg.pkl", include_str!("../schema/opkg.pkl")),
    ("/tree.pkl", include_str!("../schema/tree.pkl")),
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
        .allowed_modules(["orbital:", "pkl:", "file:"].map(String::from))
        .allowed_resources(resources)
        .environment_variables(options.environment)
        .external_properties(options.properties)
        .eval_to_json(path)
        .map_err(|err| Error::Pkl(format!("{} cannot be evaluated: {err}", options.what)))
}
