//! Treefiles: what a tree is to be, written in Pkl.
//!
//! A Treefile amends `orbital:/treefile.pkl`, which this crate carries, and
//! is evaluated in process. It says the tree's
//! platform, how it verifies, its repositories and its packages, and it is
//! all of them: applying it makes the tree be what it says. The rules are in
//! `Design.md`, under Treefiles.

use crate::{
    Arch, Error, Os, Platform, Request, Requirement, Result, schema,
    tree::{Security, Setting, TreeConfig, TrustEntry},
};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::Path,
};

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
    pub history: u16,
    /// The tree's repositories: all of them.
    pub repositories: Vec<TrustEntry>,
    /// The tree's packages, each with its publisher: these and what they
    /// need are all the tree has.
    pub packages: Vec<Request>,
}

/// What a value of a property is written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyKind {
    String,
    Int,
    Float,
    Boolean,
    /// It is none of them, a listing say: the property has the value the
    /// Treefile gives it, and cannot be given one.
    Other,
}

impl PropertyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PropertyKind::String => "String",
            PropertyKind::Int => "Int",
            PropertyKind::Float => "Float",
            PropertyKind::Boolean => "Boolean",
            PropertyKind::Other => "other",
        }
    }

    /// What `value` looks like: an integer, a Boolean, a number, or
    /// otherwise a string.
    pub fn looks(value: &str) -> PropertyKind {
        [
            PropertyKind::Int,
            PropertyKind::Boolean,
            PropertyKind::Float,
        ]
        .into_iter()
        .find(|kind| kind.fits(value))
        .unwrap_or(PropertyKind::String)
    }

    /// Whether `value` is one of this kind, as a value that is given is
    /// read: see [`Property::literal`].
    pub fn fits(self, value: &str) -> bool {
        let property = Property {
            name: String::new(),
            member: String::new(),
            kind: self,
            default: None,
            sensitive: false,
            about: None,
        };
        property.literal(value).is_ok()
    }

    /// The kind a name says: `other` for one that is none.
    pub fn of(text: &str) -> PropertyKind {
        match text {
            "String" => PropertyKind::String,
            "Int" => PropertyKind::Int,
            "Float" => PropertyKind::Float,
            "Boolean" => PropertyKind::Boolean,
            _ => PropertyKind::Other,
        }
    }
}

impl fmt::Display for PropertyKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A property a Treefile takes: a member of its class `Props`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Property {
    /// The name it is given by: the member's, or the one its `@Flag` says.
    pub name: String,
    /// The member of `Props` it is.
    pub member: String,
    pub kind: PropertyKind,
    /// What it is where no value is given, as text, if it has a default.
    pub default: Option<String>,
    /// Whether its value is not to be shown, and is not kept by a tree.
    pub sensitive: bool,
    /// What the Treefile says of it: the member's doc comment.
    pub about: Option<String>,
}

/// A string as Pkl writes one.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The URI of the file at `path`, as Pkl names a module.
fn file_uri(path: &Path) -> Result<String> {
    let whole = std::fs::canonicalize(path).map_err(crate::error::io_at(path))?;
    Ok(module_uri(&whole.to_string_lossy()))
}

/// The URI of a file whose whole path is `path`, as Pkl names a module:
/// every byte that is not a letter, a digit or one of `/-_.~` is written
/// `%XX`.
pub fn module_uri(path: &str) -> String {
    let mut uri = String::from("file://");
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                uri.push(byte as char);
            }
            other => uri.push_str(&format!("%{other:02X}")),
        }
    }
    uri
}

/// The module that asks the Treefile at `uri` what its properties are. It
/// evaluates to `properties`, a mapping from each property's name to what
/// is said of it.
pub fn asking_module(uri: &str) -> String {
    // The class is the one the Treefile's `properties` is of, whatever it
    // is named. A Treefile that does not amend the schema has no
    // `properties` at all, and takes none.
    format!(
        "import \"pkl:reflect\"\nimport {} as t\n\nproperties = if (t.toMap().getOrNull(\"properties\") == null) new Mapping {{}} else t.described(reflect.Class(t.properties.getClass()))\n",
        quoted(uri)
    )
}

/// The module that is the Treefile at `uri` with `values` for its
/// `properties`, each by the name it is given by, in the order of the names.
///
/// # Errors
///
/// [`Error::InvalidTreefile`] for a name that is none of `properties`, and
/// for a value that is not what its property is.
pub fn amending_module(
    uri: &str,
    properties: &[Property],
    values: &BTreeMap<String, String>,
) -> Result<String> {
    let mut lines = String::new();
    for (name, value) in values {
        let Some(property) = properties.iter().find(|one| one.name == *name) else {
            let has: Vec<&str> = properties.iter().map(|one| one.name.as_str()).collect();
            return Err(invalid(match has.is_empty() {
                true => format!("the Treefile takes no properties, and was given {name}"),
                false => format!(
                    "the Treefile has no property {name}: it has {}",
                    has.join(", ")
                ),
            }));
        };
        lines.push_str(&format!(
            "  {} = {}\n",
            property.member,
            property.literal(value)?
        ));
    }
    Ok(format!(
        "amends {}\n\nproperties {{\n{lines}}}\n",
        quoted(uri)
    ))
}

/// Evaluate a module that is written here, and reads the Treefile.
fn evaluate_beside(source: &str) -> Result<Value> {
    let kept = tempfile::tempdir()?;
    let path = kept.path().join("treefile.pkl");
    std::fs::write(&path, source).map_err(crate::error::io_at(&path))?;
    schema::evaluate(
        &path,
        schema::Options {
            what: "the Treefile",
            written_here: true,
            ..schema::Options::default()
        },
    )
}

impl Property {
    /// `value` as it is written in Pkl for this property. A number and a
    /// Boolean are written as they are, so they are held to be exactly
    /// that: nothing that was given is ever evaluated.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidTreefile`] for a value that is not what the property
    /// is.
    pub fn literal(&self, value: &str) -> Result<String> {
        let not = |what: &str| invalid(format!("property {}: {value:?} is not {what}", self.name));
        // A number is digits, with a `-` before them where it is less than
        // nothing: and for one that is no integer, a fraction after a `.`
        // and an exponent after an `e`. Nothing else is read as one, so
        // that every implementation reads the same.
        let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        let unsigned = value.strip_prefix('-').unwrap_or(value);
        let int = || {
            digits(unsigned)
                .then(|| value.parse::<i64>().ok())
                .flatten()
                .map(|number| number.to_string())
        };
        let float = || {
            let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
                Some((mantissa, exponent)) => (mantissa, Some(exponent)),
                None => (unsigned, None),
            };
            let (whole, fraction) = match mantissa.split_once('.') {
                Some((whole, fraction)) => (whole, Some(fraction)),
                None => (mantissa, None),
            };
            let exponent_fits = exponent.is_none_or(|exponent| {
                digits(exponent.strip_prefix(['+', '-']).unwrap_or(exponent))
            });
            if !digits(whole) || !fraction.is_none_or(digits) || !exponent_fits {
                return None;
            }
            let number = value
                .parse::<f64>()
                .ok()
                .filter(|number| number.is_finite())?;
            // in full, with no exponent, and with its fraction: as Pkl
            // reads a number that is no integer
            let written = number.to_string();
            Some(match written.contains('.') {
                true => written,
                false => format!("{written}.0"),
            })
        };
        let boolean = || matches!(value, "true" | "false").then(|| value.to_string());
        match self.kind {
            PropertyKind::String => Ok(quoted(value)),
            PropertyKind::Int => int().ok_or_else(|| not("an integer")),
            PropertyKind::Float => float().ok_or_else(|| not("a number")),
            PropertyKind::Boolean => boolean().ok_or_else(|| not("true or false")),
            PropertyKind::Other => Err(invalid(format!(
                "property {} cannot be given a value: it is not a String, an Int, a Float or a Boolean",
                self.name
            ))),
        }
    }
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
        invalid(format!("`{name}` in {} must be {must}", self.what))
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
                None => Err(self.wrong(name, &format!("an integer from 0 to {most}"))),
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
            Some(name) => Err(invalid(format!("unknown field {name:?} in {}", self.what))),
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
        Treefile::read(evaluated)
    }

    /// The properties the Treefile at `path` takes, in the order of their
    /// names: none, for one that declares none.
    ///
    /// # Errors
    ///
    /// [`Error::Pkl`] when the Treefile cannot be evaluated.
    pub fn properties(path: &Path) -> Result<Vec<Property>> {
        let asked = asking_module(&file_uri(path)?);
        let evaluated = evaluate_beside(&asked)?;
        let Some(Value::Object(described)) = evaluated.get("properties") else {
            return Ok(Vec::new());
        };
        let mut properties = Vec::new();
        for (name, about) in described {
            let text = |field: &str| about.get(field).and_then(Value::as_str);
            properties.push(Property {
                name: name.clone(),
                member: text("name").unwrap_or(name).to_string(),
                kind: PropertyKind::of(text("type").unwrap_or_default()),
                default: match about.get("fallback") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(text)) => Some(text.clone()),
                    Some(other) => Some(other.to_string()),
                },
                sensitive: about.get("sensitive") == Some(&Value::Bool(true)),
                about: text("about").map(|said| said.trim().to_string()),
            });
        }
        properties.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(properties)
    }

    /// Evaluate the Treefile at `path` with `values` for its properties,
    /// each by the name it is given by. A property that has none is its
    /// default.
    ///
    /// The values are written into a module that amends the Treefile, each
    /// as its type is written, so the Treefile's own types say whether a
    /// value will do. Nothing is read, and nothing that was given is
    /// evaluated.
    ///
    /// # Errors
    ///
    /// As [`Treefile::load`], and [`Error::InvalidTreefile`] for a name
    /// that is no property of the Treefile and for a value that is not
    /// what its property is.
    pub fn load_with(path: &Path, values: &BTreeMap<String, String>) -> Result<Treefile> {
        if values.is_empty() {
            return Treefile::load(path);
        }
        let properties = Treefile::properties(path)?;
        let amending = amending_module(&file_uri(path)?, &properties, values)?;
        Treefile::read(evaluate_beside(&amending)?)
    }

    /// Evaluate the Treefile at `path` for a tree that kept `kept` from the
    /// last time one was applied to it, with `given` now, each by the name
    /// it is given by. Gives what it says, and what the tree is to keep.
    ///
    /// - A property has the value that is given. Where none is, it has the
    ///   one the tree kept, and where the tree kept none, its default.
    /// - What the tree kept for a property the Treefile does not have any
    ///   more is not used, and is not kept again.
    /// - The value of a property that is sensitive is not kept: it is given
    ///   each time, or is its default, and where it is not given that is
    ///   warned of.
    ///
    /// # Errors
    ///
    /// As [`Treefile::load_with`].
    pub fn resolve(
        path: &Path,
        kept: &[Setting],
        given: &BTreeMap<String, String>,
    ) -> Result<(Treefile, Vec<Setting>)> {
        let properties = Treefile::properties(path)?;
        let mut values = given.clone();
        for property in &properties {
            if let Some(setting) = kept.iter().find(|setting| setting.name == property.name) {
                values
                    .entry(property.name.clone())
                    .or_insert_with(|| setting.value.clone());
            }
        }
        // A value that is sensitive is not kept, so one that is not given
        // is its default, whatever it was the last time: that is said, since
        // nothing else would show it.
        for property in &properties {
            if property.sensitive && !values.contains_key(&property.name) {
                log::warn!(
                    "the Treefile's property `{}` is sensitive, and is not remembered by the tree: it was not given, so its default is used",
                    property.name
                );
            }
        }
        let file = Treefile::load_with(path, &values)?;
        let keep = properties
            .iter()
            .filter(|property| !property.sensitive)
            .filter_map(|property| {
                Some(Setting {
                    name: property.name.clone(),
                    kind: property.kind.as_str().to_string(),
                    value: values.get(&property.name)?.clone(),
                })
            })
            .collect();
        Ok((file, keep))
    }

    /// What an evaluated Treefile says.
    fn read(evaluated: Value) -> Result<Treefile> {
        let mut fields = Fields::new(evaluated, "the Treefile")?;
        // what it was given is in what it says by now
        fields.take("properties");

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
                "`os` and `arch` must name a specific operating system and architecture, not `all`",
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
                    "`security` must be `default` or `offline`, found {other:?}"
                )));
            }
        };
        let history = fields
            .number("history", u64::from(u16::MAX))?
            .map_or(5, |count| count as u16);

        let mut repositories: Vec<TrustEntry> = Vec::new();
        for value in fields.array("repositories")? {
            let mut fields = Fields::new(value, "a repository")?;
            let address = fields
                .string("address")?
                .ok_or_else(|| invalid("`address` is required in a repository"))?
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
                    "repository {} is listed more than once",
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
                    "package {text:?} must include its publisher, as publisher/name"
                )));
            }
            if packages
                .iter()
                .any(|other| other.reference == request.reference)
            {
                return Err(invalid(format!(
                    "package {} is listed more than once",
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
            history,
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
                "`os` and `arch` must name a specific operating system and architecture, not `all`",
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
                    "repository {} is listed more than once",
                    entry.repository()
                )));
            }
        }
        let mut packages = BTreeSet::new();
        for request in &self.packages {
            if request.reference.publisher.is_none() {
                return Err(invalid(format!(
                    "package {request} must include its publisher, as publisher/name"
                )));
            }
            if !packages.insert(request.reference.to_string()) {
                return Err(invalid(format!(
                    "package {} is listed more than once",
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
            history: self.history,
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
                    "package {request} must include its publisher, as publisher/name"
                ))
            })?;
            requirements.push(request.requirement(name));
        }
        Ok(requirements)
    }
}
