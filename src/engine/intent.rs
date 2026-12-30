//! A tree's intent: what the Treefiles that were applied to it said, as
//! one.
//!
//! A Treefile is applied to a tree in one of two ways. Applied **exactly**,
//! it is the whole of the intent, in the place of what the intent was, and
//! the tree is made to be exactly what it says. Applied as a **layer**, it
//! is laid over the intent: what it says is added to what was said and is
//! what holds where both say, and the tree is added to and changed with
//! nothing taken away.
//!
//! The intent is what the Treefiles evaluated to, and it is kept in the
//! tree's database: so a tree is made again what it is to be with nothing
//! but the tree at hand. The Treefiles themselves are kept beside it as
//! they were written, so that they are evaluated again with other values
//! for their properties.

use super::treefile::{Evaluated, Treefile, unknown_property};
use crate::{
    Error, Result,
    tree::{IntentLayer, IntentRow, RecordedIntent, Setting},
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// The mode of a Treefile the intent was made anew from.
pub const EXACT: &str = "exact";
/// The mode of a Treefile that was laid over the intent.
pub const LAYER: &str = "layer";

/// A tree's intent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Intent {
    /// What the Treefiles said, as one.
    pub said: Treefile,
    /// What the properties of the Treefiles came to, in the order of their
    /// names: all but what is sensitive.
    pub properties: Vec<Setting>,
    /// The Treefiles it is from, in the order they were applied.
    pub layers: Vec<IntentLayer>,
}

impl Intent {
    /// The intent as a tree's database has it.
    pub fn record(&self) -> RecordedIntent {
        let mut rows = Vec::new();
        let mut row = |kind: &str, name: String, written: &str, value: String| {
            rows.push(IntentRow {
                kind: kind.to_string(),
                name,
                written: written.to_string(),
                value,
            });
        };
        let said = self.said.to_value();
        for name in ["os", "arch", "security", "history"] {
            match said.get(name) {
                Some(Value::String(text)) => row("setting", name.to_string(), "", text.clone()),
                Some(other) => row("setting", name.to_string(), "", other.to_string()),
                None => {}
            }
        }
        let listed = |name: &str| {
            said.get(name)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        };
        for (entry, value) in self.said.repositories.iter().zip(listed("repositories")) {
            row(
                "repository",
                entry.repository().to_string(),
                "",
                value.to_string(),
            );
        }
        for request in &self.said.packages {
            row(
                "package",
                request.reference.to_string(),
                "",
                request.to_string(),
            );
        }
        // a namespace is said, and then each setting of it: so that one
        // with nothing said of it is there still
        for (namespace, settings) in &self.said.config {
            row("config", namespace.clone(), "namespace", String::new());
            for setting in settings {
                row(
                    "config",
                    format!("{namespace}.{}", setting.name),
                    &setting.kind,
                    setting.value.clone(),
                );
            }
        }
        for property in &self.properties {
            row(
                "property",
                property.name.clone(),
                &property.kind,
                property.value.clone(),
            );
        }
        RecordedIntent {
            rows,
            layers: self.layers.clone(),
        }
    }

    /// The intent a tree's database has.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidTreefile`] where what is recorded is not what a
    /// Treefile may say, and the error of whichever rule a value breaks.
    pub fn read(recorded: RecordedIntent) -> Result<Intent> {
        let bad = |why: String| Error::InvalidTreefile(format!("the tree's intent: {why}"));
        let mut whole = serde_json::Map::new();
        let (mut repositories, mut packages) = (Vec::new(), Vec::new());
        let mut properties = Vec::new();
        let mut config: BTreeMap<String, Vec<Setting>> = BTreeMap::new();
        for row in recorded.rows {
            match row.kind.as_str() {
                "setting" if row.name == "history" => {
                    let count: u64 = row
                        .value
                        .parse()
                        .map_err(|_| bad(format!("history is {:?}", row.value)))?;
                    whole.insert(row.name, count.into());
                }
                "setting" => {
                    whole.insert(row.name, row.value.into());
                }
                "repository" => repositories.push(
                    serde_json::from_str::<Value>(&row.value)
                        .map_err(|error| bad(format!("repository {}: {error}", row.name)))?,
                ),
                "package" => packages.push(Value::from(row.value)),
                "config" => match row.name.split_once('.') {
                    None => {
                        config.entry(row.name).or_default();
                    }
                    Some((namespace, name)) => config
                        .entry(namespace.to_string())
                        .or_default()
                        .push(Setting {
                            name: name.to_string(),
                            kind: row.written,
                            value: row.value,
                        }),
                },
                "property" => properties.push(Setting {
                    name: row.name,
                    kind: row.written,
                    value: row.value,
                }),
                other => return Err(bad(format!("unknown kind {other:?}"))),
            }
        }
        whole.insert("repositories".into(), repositories.into());
        whole.insert("packages".into(), packages.into());
        properties.sort();
        let mut said = Treefile::from_value(Value::Object(whole))?;
        // as it was recorded, and not as it would be read again: a value
        // that is JSON is kept as the text it was
        for settings in config.values_mut() {
            settings.sort();
        }
        said.config = config;
        said.validate()?;
        Ok(Intent {
            said,
            properties,
            layers: recorded.layers,
        })
    }
}

/// A Treefile that is applied: where it is, and what it is called in what
/// is recorded and said of it, which for one that was read from standard
/// input is not where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreefileAt {
    pub path: PathBuf,
    pub origin: String,
}

impl TreefileAt {
    /// A Treefile at `path`, called by its path.
    pub fn at(path: impl Into<PathBuf>) -> TreefileAt {
        let path = path.into();
        TreefileAt {
            origin: path.display().to_string(),
            path,
        }
    }
}

/// What is asked of a tree's intent.
#[derive(Clone, Debug, Default)]
pub struct Asked {
    /// The Treefiles to apply, in order. With none, the intent the tree
    /// has is applied again.
    pub files: Vec<TreefileAt>,
    /// Whether they are laid over the intent, and are not in its place.
    pub layer: bool,
    /// Values for the properties of the Treefiles, each by the name it is
    /// given by. Each Treefile takes those that are its own.
    pub given: BTreeMap<String, String>,
    /// Whether the values the tree kept from before are left out.
    pub forget: bool,
}

/// What is done to the tree for what was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// The tree is made exactly what the intent says: what the intent does
    /// not have is taken away.
    Exactly,
    /// The tree is given what these Treefiles said, as one, and nothing is
    /// taken away.
    Adding(Treefile),
}

/// What comes of what was asked: see [`work_out`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// The intent the tree is to have.
    pub intent: Intent,
    pub change: Change,
    /// The values the tree is to keep for the next time: what the
    /// properties were given.
    pub keep: Vec<Setting>,
    /// Whether nothing was evaluated: the intent is the one the tree had.
    pub as_recorded: bool,
}

/// One set of settings laid over another, by name, in the order of the
/// names.
fn laid(under: &[Setting], over: &[Setting]) -> Vec<Setting> {
    let mut all: BTreeMap<&str, &Setting> = BTreeMap::new();
    for setting in under.iter().chain(over) {
        all.insert(&setting.name, setting);
    }
    all.into_values().cloned().collect()
}

/// Evaluate each of `paths` with the values `given` and `kept`: each takes
/// those that are its own.
///
/// # Errors
///
/// What [`Treefile::resolve`] gives, and [`Error::InvalidTreefile`] for a
/// value that was given by a name that is no property of any of them.
fn evaluate_all(
    paths: &[&Path],
    kept: &[Setting],
    given: &BTreeMap<String, String>,
) -> Result<Vec<Evaluated>> {
    let mut all = Vec::new();
    for path in paths {
        all.push(Treefile::resolve(path, kept, given)?);
    }
    for name in given.keys() {
        let known = |one: &Evaluated| one.properties.iter().any(|property| property.name == *name);
        if !all.iter().any(known) {
            let every: Vec<_> = all
                .iter()
                .flat_map(|one| one.properties.iter().cloned())
                .collect();
            return Err(unknown_property(name, &every));
        }
    }
    Ok(all)
}

/// Whether the Treefile whose text is `source` says, alone and with the
/// values it was evaluated with, what `evaluated` says: one that imports
/// files beside it does not, and cannot be evaluated again from its text.
fn replayable(source: &str, evaluated: &Evaluated) -> bool {
    let alone = || -> Result<bool> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Treefile");
        std::fs::write(&path, source).map_err(crate::error::io_at(&path))?;
        // what the first evaluation warned of is not said twice
        let again = Treefile::resolve_saying(&path, &[], &evaluated.values, false)?;
        Ok(again.file == evaluated.file && again.resolved == evaluated.resolved)
    };
    alone().unwrap_or(false)
}

/// Work out what comes of what is `asked` of a tree whose intent is
/// `recorded` and which kept `kept` for the properties of its Treefiles.
/// Nothing is changed: the Treefiles are evaluated, and that is all.
///
/// - **With Treefiles, and not as layers,** the intent is what they say,
///   the first and each after it laid over it, in the place of what it
///   was: and the tree is made exactly that.
/// - **With Treefiles as layers,** they are laid over the intent, in
///   order, and the tree is given what they say. One that is the same as
///   the one before it, as it was written, is recorded once: so a Treefile
///   is laid over a tree again and again, and the intent is no longer for
///   it.
/// - **With none,** the intent is as it was, and the tree is made exactly
///   that. Where values are given, or those kept are left out, every
///   Treefile the intent is from is evaluated again with them, and the
///   intent is what they say now.
///
/// `now` is the time, as it is recorded for a Treefile that is applied.
///
/// # Errors
///
/// - [`Error::NoIntent`] with no Treefile and no intent.
/// - [`Error::NotReplayable`] where the intent is to be evaluated again
///   and a Treefile it is from cannot be.
/// - What evaluating a Treefile gives, and [`Error::InvalidPlatform`] for
///   Treefiles that are not for one platform.
pub fn work_out(
    recorded: Option<&Intent>,
    kept: &[Setting],
    asked: &Asked,
    now: &str,
) -> Result<Outcome> {
    let kept_used: &[Setting] = match asked.forget {
        true => &[],
        false => kept,
    };
    if asked.files.is_empty() {
        let Some(recorded) = recorded else {
            return Err(Error::NoIntent(
                "no Treefile has been applied to the tree".to_string(),
            ));
        };
        if asked.given.is_empty() && !asked.forget {
            return Ok(Outcome {
                intent: recorded.clone(),
                change: Change::Exactly,
                keep: kept.to_vec(),
                as_recorded: true,
            });
        }
        if let Some(layer) = recorded.layers.iter().find(|layer| !layer.replayable) {
            return Err(Error::NotReplayable(format!(
                "the tree does not have all of the Treefile {}, which imports other files",
                layer.origin
            )));
        }
        let dir = tempfile::tempdir()?;
        let mut paths = Vec::new();
        for (index, layer) in recorded.layers.iter().enumerate() {
            let at = dir.path().join(index.to_string());
            std::fs::create_dir(&at).map_err(crate::error::io_at(&at))?;
            let path = at.join("Treefile");
            std::fs::write(&path, &layer.source).map_err(crate::error::io_at(&path))?;
            paths.push(path);
        }
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let evaluated = evaluate_all(&paths, kept_used, &asked.given)?;
        let (said, properties, keep) = as_one(&evaluated)?;
        return Ok(Outcome {
            intent: Intent {
                said,
                properties,
                layers: recorded.layers.clone(),
            },
            change: Change::Exactly,
            keep,
            as_recorded: false,
        });
    }

    let paths: Vec<&Path> = asked.files.iter().map(|file| file.path.as_path()).collect();
    let evaluated = evaluate_all(&paths, kept_used, &asked.given)?;
    let (said, properties, keep) = as_one(&evaluated)?;
    let mut layers = Vec::new();
    for (index, (file, one)) in asked.files.iter().zip(&evaluated).enumerate() {
        let source =
            std::fs::read_to_string(&file.path).map_err(crate::error::io_at(&file.path))?;
        layers.push(IntentLayer {
            mode: match asked.layer || index > 0 {
                true => LAYER.to_string(),
                false => EXACT.to_string(),
            },
            origin: file.origin.clone(),
            applied: now.to_string(),
            replayable: replayable(&source, one),
            source,
        });
    }
    if !asked.layer {
        return Ok(Outcome {
            intent: Intent {
                said,
                properties,
                layers,
            },
            change: Change::Exactly,
            keep,
            as_recorded: false,
        });
    }
    let mut intent = match recorded {
        Some(recorded) => recorded.clone(),
        None => Intent {
            said: Treefile::empty(),
            properties: Vec::new(),
            layers: Vec::new(),
        },
    };
    intent.said.merge(&said)?;
    intent.properties = laid(&intent.properties, &properties);
    // A Treefile that is laid over itself is there once: the same one
    // applied again and again does not make the intent longer. Only one
    // that follows itself is so, since laid over another it is what holds.
    for layer in layers {
        match intent.layers.last_mut() {
            Some(last) if last.source == layer.source => {
                *last = IntentLayer {
                    mode: last.mode.clone(),
                    ..layer
                };
            }
            _ => intent.layers.push(layer),
        }
    }
    // what was kept for a property of these Treefiles is left out with
    // the rest, where it is to be: what other Treefiles were given stays
    let theirs = |setting: &&Setting| {
        evaluated.iter().any(|one| {
            one.properties
                .iter()
                .any(|property| property.name == setting.name)
        })
    };
    let under: Vec<Setting> = kept
        .iter()
        .filter(|setting| !(asked.forget && theirs(setting)))
        .cloned()
        .collect();
    Ok(Outcome {
        intent,
        change: Change::Adding(said),
        keep: laid(&under, &keep),
        as_recorded: false,
    })
}

/// What Treefiles that were evaluated say as one, each laid over those
/// before it: what they say, what their properties came to, and what
/// their properties were given.
fn as_one(evaluated: &[Evaluated]) -> Result<(Treefile, Vec<Setting>, Vec<Setting>)> {
    let mut said = Treefile::empty();
    let (mut properties, mut keep) = (Vec::new(), Vec::new());
    for one in evaluated {
        said.merge(&one.file)?;
        properties = laid(&properties, &one.resolved);
        keep = laid(&keep, &one.given);
    }
    Ok((said, properties, keep))
}
