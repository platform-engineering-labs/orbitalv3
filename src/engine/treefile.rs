//! Treefiles: what a tree is to be, written in Pkl.
//!
//! A Treefile amends `orbital:/treefile.pkl`, which this crate carries, and
//! is evaluated in process, as a tree's `tree.pkl` is. It says the tree's
//! platform, how it verifies, its repositories and its packages, and it is
//! all of them: applying it makes the tree be what it says. The rules are in
//! `Design.md`, under Treefiles.

use crate::{
    Arch, Error, Os, Platform, Request, Requirement, Result, schema,
    tree::{Security, TreeConfig, TrustEntry},
};
use serde_json::{Map, Value};
use std::{collections::BTreeSet, path::Path};

/// The name a Treefile has.
pub const FILE_NAME: &str = "Treefile";

/// What a Treefile says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Treefile {
    /// The operating system the tree's packages are for, where it is said.
    pub os: Option<Os>,
    /// The architecture the tree's packages are for, where it is said.
    pub arch: Option<Arch>,
    pub security: Security,
    pub reversible: u16,
    /// The tree's repositories: all of them.
    pub repositories: Vec<TrustEntry>,
    /// The tree's packages, each with its publisher: these and what they
    /// need are all the tree has.
    pub packages: Vec<Request>,
}

fn invalid(why: impl std::fmt::Display) -> Error {
    Error::InvalidTreefile(why.to_string())
}

/// The fields of an evaluated object, each taken once. One that is absent
/// and one that is null are the same.
struct Fields {
    what: &'static str,
    fields: Map<String, Value>,
}

impl Fields {
    fn new(value: Value, what: &'static str) -> Result<Fields> {
        match value {
            Value::Object(fields) => Ok(Fields { what, fields }),
            _ => Err(invalid(format!("{what} must be an object"))),
        }
    }

    fn take(&mut self, name: &str) -> Option<Value> {
        self.fields.remove(name).filter(|value| !value.is_null())
    }

    fn wrong(&self, name: &str, must: &str) -> Error {
        invalid(format!("{name} of {} must be {must}", self.what))
    }

    fn string(&mut self, name: &str) -> Result<Option<String>> {
        match self.take(name) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text)),
            Some(_) => Err(self.wrong(name, "a string")),
        }
    }

    fn array(&mut self, name: &str) -> Result<Vec<Value>> {
        match self.take(name) {
            None => Ok(Vec::new()),
            Some(Value::Array(values)) => Ok(values),
            Some(_) => Err(self.wrong(name, "a listing")),
        }
    }

    fn number(&mut self, name: &str, most: u64) -> Result<Option<u64>> {
        match self.take(name) {
            None => Ok(None),
            Some(value) => match value.as_u64().filter(|number| *number <= most) {
                Some(number) => Ok(Some(number)),
                None => Err(self.wrong(name, &format!("a whole number from 0 to {most}"))),
            },
        }
    }

    fn boolean(&mut self, name: &str) -> Result<Option<bool>> {
        match self.take(name) {
            None => Ok(None),
            Some(Value::Bool(value)) => Ok(Some(value)),
            Some(_) => Err(self.wrong(name, "true or false")),
        }
    }

    /// Nothing may be left that was not asked for.
    fn finish(self) -> Result<()> {
        match self.fields.keys().next() {
            None => Ok(()),
            Some(name) => Err(invalid(format!(
                "{} has the unknown field {name:?}",
                self.what
            ))),
        }
    }
}

impl Treefile {
    /// Evaluate the Treefile at `path`.
    ///
    /// It may import the schema, Pkl's own modules and files. It reads
    /// nothing: not the environment, not a property and not a file.
    ///
    /// # Errors
    ///
    /// [`Error::Pkl`] when it cannot be evaluated,
    /// [`Error::InvalidTreefile`] when what it evaluates to is not the
    /// shape of one, and the error of whichever rule a value breaks.
    pub fn load(path: &Path) -> Result<Treefile> {
        // with nothing allowed to be read
        let evaluated = schema::evaluate(
            path,
            schema::Options {
                what: "the Treefile",
                ..schema::Options::default()
            },
        )?;
        let mut fields = Fields::new(evaluated, "the Treefile")?;

        let os = match fields.string("os")? {
            Some(text) => Some(text.parse::<Os>()?),
            None => None,
        };
        let arch = match fields.string("arch")? {
            Some(text) => Some(text.parse::<Arch>()?),
            None => None,
        };
        if os == Some(Os::All) || arch == Some(Arch::All) {
            return Err(invalid(
                "a tree is for an operating system and an architecture of its own, and not all",
            ));
        }
        if let (Some(os), Some(arch)) = (os, arch) {
            Platform::new(os, arch)?;
        }
        let security = match fields.string("security")?.as_deref() {
            None | Some("default") => Security::Default,
            Some("offline") => Security::Offline,
            Some(other) => {
                return Err(invalid(format!(
                    "the security {other:?} is not default or offline"
                )));
            }
        };
        let reversible = fields
            .number("reversible", u64::from(u16::MAX))?
            .map_or(5, |count| count as u16);

        let mut repositories: Vec<TrustEntry> = Vec::new();
        for value in fields.array("repositories")? {
            let mut fields = Fields::new(value, "a repository")?;
            let address = fields
                .string("address")?
                .ok_or_else(|| invalid("a repository has no address"))?
                .parse()?;
            let mut channels = BTreeSet::new();
            for channel in fields.array("channels")? {
                let Value::String(channel) = channel else {
                    return Err(fields.wrong("channels", "a listing of strings"));
                };
                channels.insert(channel.parse()?);
            }
            let mut entry = TrustEntry::new(address, channels);
            entry.publish = fields
                .string("publish")?
                .map(|uri| uri.parse())
                .transpose()?;
            let most = u64::from(u32::MAX);
            entry.priority = fields.number("priority", most)?.unwrap_or(0) as u32;
            entry.prune = fields.number("prune", most)?.unwrap_or(0) as u32;
            entry.enabled = fields.boolean("enabled")?.unwrap_or(true);
            entry.fetch_credential = fields.string("fetchCredential")?;
            entry.publish_credential = fields.string("publishCredential")?;
            fields.finish()?;
            entry.validate()?;
            if repositories
                .iter()
                .any(|other| other.repository() == entry.repository())
            {
                return Err(invalid(format!(
                    "the repository {} is listed more than once",
                    entry.repository()
                )));
            }
            repositories.push(entry);
        }

        let mut packages: Vec<Request> = Vec::new();
        for value in fields.array("packages")? {
            let Value::String(text) = value else {
                return Err(fields.wrong("packages", "a listing of strings"));
            };
            let request: Request = text.parse()?;
            if request.reference.publisher.is_none() {
                return Err(invalid(format!(
                    "the package {text:?} is named without its publisher"
                )));
            }
            if packages
                .iter()
                .any(|other| other.reference == request.reference)
            {
                return Err(invalid(format!(
                    "the package {} is listed more than once",
                    request.reference
                )));
            }
            packages.push(request);
        }
        fields.finish()?;

        let file = Treefile {
            os,
            arch,
            security,
            reversible,
            repositories,
            packages,
        };
        file.validate()?;
        Ok(file)
    }

    /// Whether this is what a Treefile may say, by the rules a file is
    /// read by. One that was read is; one that a program made may not be,
    /// and is looked at before anything is done with it.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidTreefile`] for a platform that is `all`, a
    /// repository or a package that is listed twice, and a package that is
    /// named without its publisher; [`Error::InvalidPlatform`] for an
    /// operating system and an architecture that are no platform; and what
    /// [`TrustEntry::validate`] gives.
    pub fn validate(&self) -> Result<()> {
        if self.os == Some(Os::All) || self.arch == Some(Arch::All) {
            return Err(invalid(
                "a tree is for an operating system and an architecture of its own, and not all",
            ));
        }
        if let (Some(os), Some(arch)) = (self.os, self.arch) {
            Platform::new(os, arch)?;
        }
        let mut repositories = BTreeSet::new();
        for entry in &self.repositories {
            entry.validate()?;
            if !repositories.insert(entry.repository()) {
                return Err(invalid(format!(
                    "the repository {} is listed more than once",
                    entry.repository()
                )));
            }
        }
        let mut packages = BTreeSet::new();
        for request in &self.packages {
            if request.reference.publisher.is_none() {
                return Err(invalid(format!(
                    "the package {request} is named without its publisher"
                )));
            }
            if !packages.insert(request.reference.to_string()) {
                return Err(invalid(format!(
                    "the package {} is listed more than once",
                    request.reference
                )));
            }
        }
        Ok(())
    }

    /// The configuration of a tree that is made from this on `machine`:
    /// what the file does not say of the platform is the machine's.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidPlatform`] where the two are not a platform a tree
    /// may be for.
    pub fn config(&self, machine: Platform) -> Result<TreeConfig> {
        let platform = Platform::new(
            self.os.unwrap_or(machine.os()),
            self.arch.unwrap_or(machine.arch()),
        )?;
        Ok(TreeConfig {
            security: self.security,
            reversible: self.reversible,
            ..TreeConfig::new(platform)?
        })
    }

    /// What the packages are as requirements, in the order of the file.
    ///
    /// # Errors
    ///
    /// What [`Treefile::validate`] gives: nothing is left out of what a
    /// Treefile lists, since what is not listed is removed.
    pub fn requirements(&self) -> Result<Vec<Requirement>> {
        self.validate()?;
        let mut requirements = Vec::new();
        for request in &self.packages {
            let name = request.reference.package_name().ok_or_else(|| {
                invalid(format!(
                    "the package {request} is named without its publisher"
                ))
            })?;
            requirements.push(request.requirement(name));
        }
        Ok(requirements)
    }
}
