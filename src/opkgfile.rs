//! Opkgfiles: what a package is, written in Pkl.
//!
//! An Opkgfile amends `orbital:/opkg.pkl`, which this crate carries and serves
//! itself, and is evaluated in process: no `pkl` has to be installed. Pkl gives
//! defaults and catches a mistake early. Every rule is checked here again, on
//! what the evaluation gives.

use crate::{
    BuildTime, Error, Header, Metadata, Mode, PackageName, Platform, Reference, Requirement,
    Result, Version,
    build::{Declared, Spec},
};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, path::Path};

/// The name an Opkgfile has.
pub const FILE_NAME: &str = "Opkgfile";

/// The scheme the schema is served under: an Opkgfile starts with
/// `amends "orbital:/opkg.pkl"`.
const SCHEME: &str = "orbital";

/// The schema, by the path each module is served at.
const SCHEMA: [(&str, &str); 4] = [
    ("/opkg.pkl", include_str!("../schema/opkg.pkl")),
    ("/action.pkl", include_str!("../schema/action.pkl")),
    ("/platform.pkl", include_str!("../schema/platform.pkl")),
    (
        "/requirement.pkl",
        include_str!("../schema/requirement.pkl"),
    ),
];

/// What an Opkgfile is evaluated with.
#[derive(Clone, Debug)]
pub struct Options {
    /// What the package is built for. An Opkgfile reads it as `prop:os` and
    /// `prop:arch`, and may state another.
    pub platform: Platform,
    /// The environment an Opkgfile reads with `read("env:NAME")`: exactly
    /// this, whatever the process's own is. [`Options::new`] gives the
    /// process's.
    pub environment: BTreeMap<String, String>,
    /// When the package is built, which completes its version.
    pub build_time: BuildTime,
}

impl Options {
    /// Options for a build in this process: an Opkgfile reads the environment
    /// the process has, which is where a build's version and metadata are
    /// usually found.
    ///
    /// A variable whose name or value is not Unicode is left out.
    pub fn new(platform: Platform, build_time: BuildTime) -> Options {
        Options {
            platform,
            environment: std::env::vars_os()
                .filter_map(|(name, value)| {
                    Some((name.into_string().ok()?, value.into_string().ok()?))
                })
                .collect(),
            build_time,
        }
    }
}

/// Evaluate the Opkgfile at `path`.
///
/// # Errors
///
/// [`Error::Pkl`] when it cannot be evaluated, [`Error::InvalidOpkgfile`] when
/// what it evaluates to is not the shape of one, and the error of whichever
/// rule of the model a value breaks.
pub fn load(path: &Path, options: &Options) -> Result<Spec> {
    let reader = |uri: &str| -> pklr::Result<Option<String>> {
        Ok(uri
            .strip_prefix(SCHEME)
            .and_then(|rest| rest.strip_prefix(':'))
            .and_then(|path| SCHEMA.iter().find(|(served, _)| *served == path))
            .map(|(_, source)| source.to_string()))
    };
    let evaluated = pklr::EvaluatorBuilder::new()
        .module_reader(SCHEME, reader)
        // the schema, Pkl's own modules, and files: nothing is fetched
        .allowed_modules(["orbital:", "pkl:", "file:"].map(String::from))
        // what `read` may name: the environment given, the platform, and
        // files. Stated here, and not left to how the evaluator is built.
        .allowed_resources(["env:", "prop:", "file:"].map(String::from))
        .environment_variables(options.environment.clone())
        .external_properties([
            ("os".to_string(), options.platform.os.to_string()),
            ("arch".to_string(), options.platform.arch.to_string()),
        ])
        .eval_to_json(path)
        .map_err(|err| Error::Pkl(err.to_string()))?;
    spec(evaluated, options.build_time)
}

/// The spec that an evaluated Opkgfile states.
fn spec(evaluated: Value, build_time: BuildTime) -> Result<Spec> {
    let mut fields = Fields::new(evaluated, "the Opkgfile")?;
    let name = fields.string("name")?.parse()?;
    let mut version: Version = fields.string("version")?.parse()?;
    version.build_time = Some(build_time);
    let publisher: opki::Domain = fields.string("publisher")?.parse()?;
    let originator = fields.optional_string("originator")?;
    let license = fields.optional_string("license")?;
    let os = fields.string("os")?.parse()?;
    let arch = fields.string("arch")?.parse()?;
    let summary = fields.string("summary")?;
    let description = fields.string("description")?;

    let mut requirements = Vec::new();
    for value in fields.optional_array("requirements")? {
        let mut fields = Fields::new(value, "a requirement")?;
        // a name without a publisher is a package of this one's publisher
        let reference: Reference = fields.string("name")?.parse()?;
        let requirement = Requirement {
            name: PackageName::new(
                reference.publisher.unwrap_or_else(|| publisher.clone()),
                reference.name,
            ),
            method: fields.string("method")?.parse()?,
            operator: fields.string("operator")?.parse()?,
            version: fields
                .optional_string("version")?
                .map(|version| version.parse())
                .transpose()?,
        };
        fields.finish()?;
        requirements.push(requirement);
    }

    let mut metadata = Metadata::new();
    for (namespace, value) in fields.optional_object("metadata")? {
        let Value::Object(entries) = value else {
            return Err(Error::InvalidOpkgfile(format!(
                "the metadata namespace {namespace:?} must be a mapping"
            )));
        };
        let mut values = BTreeMap::new();
        for (key, value) in entries {
            let Value::String(value) = value else {
                return Err(Error::InvalidOpkgfile(format!(
                    "the metadata value {namespace:?}.{key:?} must be a string"
                )));
            };
            values.insert(key, value);
        }
        metadata.insert(namespace, values);
    }

    let mut actions = Vec::new();
    for value in fields.optional_array("actions")? {
        let mut fields = Fields::new(value, "an action")?;
        let kind = fields.string("type")?;
        let path = fields.string("path")?.parse()?;
        let owner = fields
            .optional_string("owner")?
            .map(|owner| owner.parse())
            .transpose()?;
        let group = fields
            .optional_string("group")?
            .map(|group| group.parse())
            .transpose()?;
        let action = match kind.as_str() {
            "Dir" => Declared::Dir {
                path,
                owner,
                group,
                mode: fields.optional_mode("mode")?,
            },
            "File" => Declared::File {
                path,
                owner,
                group,
                mode: fields.optional_mode("mode")?,
            },
            "SymLink" => Declared::SymLink {
                path,
                owner,
                group,
                target: fields.string("target")?.parse()?,
            },
            other => {
                return Err(Error::InvalidOpkgfile(format!(
                    "an action has the type {other:?}, which is not Dir, File or SymLink"
                )));
            }
        };
        fields.finish()?;
        actions.push(action);
    }
    fields.finish()?;

    let header = Header {
        name,
        version,
        publisher,
        originator,
        license,
        arch,
        os,
        summary,
        description,
        requirements,
        metadata,
    };
    header.validate()?;
    Ok(Spec { header, actions })
}

/// The fields of an evaluated object, each taken once.
struct Fields {
    what: &'static str,
    fields: Map<String, Value>,
}

impl Fields {
    fn new(value: Value, what: &'static str) -> Result<Fields> {
        match value {
            Value::Object(fields) => Ok(Fields { what, fields }),
            _ => Err(Error::InvalidOpkgfile(format!("{what} must be an object"))),
        }
    }

    /// The field `name`, with an absent one and a null one the same.
    fn take(&mut self, name: &str) -> Option<Value> {
        self.fields.remove(name).filter(|value| !value.is_null())
    }

    fn wrong(&self, name: &str, must: &str) -> Error {
        Error::InvalidOpkgfile(format!("{name} of {} must be {must}", self.what))
    }

    fn string(&mut self, name: &str) -> Result<String> {
        self.optional_string(name)?
            .ok_or_else(|| Error::InvalidOpkgfile(format!("{} has no {name}", self.what)))
    }

    fn optional_string(&mut self, name: &str) -> Result<Option<String>> {
        match self.take(name) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text)),
            Some(_) => Err(self.wrong(name, "a string")),
        }
    }

    fn optional_array(&mut self, name: &str) -> Result<Vec<Value>> {
        match self.take(name) {
            None => Ok(Vec::new()),
            Some(Value::Array(values)) => Ok(values),
            Some(_) => Err(self.wrong(name, "a listing")),
        }
    }

    fn optional_object(&mut self, name: &str) -> Result<Map<String, Value>> {
        match self.take(name) {
            None => Ok(Map::new()),
            Some(Value::Object(fields)) => Ok(fields),
            Some(_) => Err(self.wrong(name, "a mapping")),
        }
    }

    /// A mode, which an Opkgfile writes as a number: `0o755`.
    fn optional_mode(&mut self, name: &str) -> Result<Option<Mode>> {
        match self.take(name) {
            None => Ok(None),
            Some(value) => value
                .as_u64()
                .and_then(|bits| u16::try_from(bits).ok())
                .and_then(Mode::new)
                .map(Some)
                .ok_or_else(|| self.wrong(name, "a whole number from 0 to 0o7777")),
        }
    }

    /// Nothing may be left that was not asked for.
    fn finish(self) -> Result<()> {
        match self.fields.keys().next() {
            None => Ok(()),
            Some(name) => Err(Error::InvalidOpkgfile(format!(
                "{} has the unknown field {name:?}",
                self.what
            ))),
        }
    }
}
