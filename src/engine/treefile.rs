//! Treefiles: what a tree is to be, written in Pkl.
//!
//! A Treefile amends `orbital:/treefile.pkl`, which this crate carries, and
//! is evaluated in process. It says the tree's
//! platform, how it verifies, its repositories and its packages, and it is
//! all of them: applying it makes the tree be what it says. The rules are in
//! `Design.md`, under Treefiles.

use crate::{
    Arch, Error, Mode, Os, Owner, PackageName, Platform, Request, Requirement, Result, Template,
    TreePath,
    repository::{Address, Channel, RepositoryName},
    schema,
    tree::{Security, Setting, TreeConfig, TrustEntry},
};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::Path,
};

/// The records publishers have of where their repositories are, as they
/// were looked up: by publisher.
pub type RepositoryRecords = BTreeMap<opki::Domain, Vec<opki::dns::Repo>>;

/// The name a Treefile has.
pub const FILE_NAME: &str = "Treefile";

/// How many transactions keep what they removed, where a Treefile does not
/// say.
pub const HISTORY: u16 = 5;

/// What a Treefile says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Treefile {
    /// The operating system the tree's packages are for, where it is said.
    pub os: Option<Os>,
    /// The architecture the tree's packages are for, where it is said.
    pub arch: Option<Arch>,
    /// How what is installed is verified, where it is said: where it is
    /// not, [`Security::Default`].
    pub security: Option<Security>,
    /// How many transactions keep what they removed, where it is said:
    /// where it is not, [`HISTORY`].
    pub history: Option<u16>,
    /// The tree's repositories that are given by where they are. With
    /// [`Treefile::named`] they are all of the tree's repositories.
    pub repositories: Vec<TrustEntry>,
    /// The tree's repositories that are given by their short names,
    /// `publisher/reponame`: where each is is found when the Treefile is
    /// applied, and again each time the tree reaches it.
    pub named: Vec<NamedRepository>,
    /// The tree's packages, each with its publisher: these and what they
    /// need are all the tree has.
    pub packages: Vec<Request>,
    /// What the tree is told, by namespace, each namespace's settings in
    /// the order of their names. A namespace that is here is exactly what
    /// is here of it, and one that is not is not this Treefile's.
    pub config: BTreeMap<String, Vec<Setting>>,
    /// The tree's own templates, each of a package and by a name: in the
    /// order of the packages and then of the names.
    pub templates: Vec<TreeTemplate>,
}

/// A repository a Treefile gives by its short name, `publisher/reponame`,
/// and not by where it is: everything an entry of the trust list has but
/// its address, which is found when the Treefile is applied. It is how one
/// is given for what is opened too: see
/// [`Open::named_repositories`](super::Open::named_repositories), where it
/// is found when the tree is opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedRepository {
    /// Which repository.
    pub name: RepositoryName,
    /// Where to publish to, if that is somewhere else than where it is
    /// found.
    pub publish: Option<Address>,
    /// The channels the tree takes packages from: at least one.
    pub channels: BTreeSet<Channel>,
    /// Which repository comes first: a lower number does.
    pub priority: u32,
    /// How many versions of a package a publish keeps. 0 keeps them all.
    pub prune: u32,
    /// Whether the tree uses it.
    pub enabled: bool,
    /// The name of the credential to fetch with.
    pub fetch_credential: Option<String>,
    /// The name of the credential to publish with.
    pub publish_credential: Option<String>,
}

impl NamedRepository {
    /// The repository `name`, with the channels `channels`: used, with
    /// priority 0, keeping every version, and with what the machine has
    /// for credentials.
    pub fn new(name: RepositoryName, channels: BTreeSet<Channel>) -> NamedRepository {
        NamedRepository {
            name,
            publish: None,
            channels,
            priority: 0,
            prune: 0,
            enabled: true,
            fetch_credential: None,
            publish_credential: None,
        }
    }

    /// Its entry in a trust list, found at `address`: one that was added
    /// by its short name, as [`TrustEntry::named`] is.
    pub fn at(&self, address: Address) -> TrustEntry {
        TrustEntry {
            address,
            shorthand: true,
            publish: self.publish.clone(),
            channels: self.channels.clone(),
            priority: self.priority,
            prune: self.prune,
            enabled: self.enabled,
            fetch_credential: self.fetch_credential.clone(),
            publish_credential: self.publish_credential.clone(),
        }
    }

    /// # Errors
    ///
    /// As [`TrustEntry::validate`].
    pub fn validate(&self) -> Result<()> {
        crate::tree::held_to(
            &self.name,
            &self.channels,
            self.publish.as_ref(),
            [&self.fetch_credential, &self.publish_credential],
        )
    }
}

/// A template a tree has of its own, for a package: see
/// [`Treefile::templates`].
///
/// One of a name the package has a template of is in that one's place: its
/// text is this one's, and where it is written and how are the package's
/// but for what is said here. One of another name is the tree's alone, and
/// says where it is written.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TreeTemplate {
    /// The package it is of.
    pub package: PackageName,
    /// What it is called.
    pub name: String,
    /// The template itself.
    pub text: String,
    /// Where what it writes goes in a tree, where that is said.
    pub path: Option<TreePath>,
    pub mode: Option<Mode>,
    pub owner: Option<Owner>,
    pub group: Option<Owner>,
}

/// The namespaces a Treefile does not say: they are the tree's own.
pub const RESERVED: [&str; 3] = ["tree", "properties", "sys"];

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
            runtime: false,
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
    /// Whether it may be given when a tree is configured, and not only when
    /// a Treefile is applied.
    pub runtime: bool,
    /// What the Treefile says of it: the member's doc comment.
    pub about: Option<String>,
}

/// A string as Pkl writes one.
pub(crate) fn quoted(text: &str) -> String {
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
            return Err(unknown_property(name, properties));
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
    /// What an evaluated value of this property is said as: a string as it
    /// is, a number that is no integer in full and with its fraction, and
    /// what is none of the four as JSON. Nothing, for null.
    pub fn said(&self, value: &Value) -> Option<String> {
        match (self.kind, value) {
            (_, Value::Null) => None,
            (_, Value::String(text)) => Some(text.clone()),
            (PropertyKind::Float, Value::Number(number)) => {
                let written = number.as_f64()?.to_string();
                Some(match written.contains('.') {
                    true => written,
                    false => format!("{written}.0"),
                })
            }
            (_, other) => Some(other.to_string()),
        }
    }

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

/// What reading an evaluated Treefile gives: what it says, what its
/// properties came to, each by the name of its member, and the files it
/// named and did not import, each where it was and its text.
type Read = (Treefile, Map<String, Value>, Vec<(String, String)>);

/// A Treefile as it was evaluated for a tree: see [`Treefile::resolve`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evaluated {
    /// What it says.
    pub file: Treefile,
    /// The properties it takes.
    pub properties: Vec<Property>,
    /// What it was evaluated with, each by the name it is given by: what
    /// was given, and what the tree kept.
    pub values: BTreeMap<String, String>,
    /// Of `values`, what the tree is to keep: all but what is sensitive.
    pub given: Vec<Setting>,
    /// What each property came to, its default where it was given nothing:
    /// all but what is sensitive, and what came to nothing.
    pub resolved: Vec<Setting>,
    /// The files it named and did not import, each where it was beside the
    /// Treefile and its text: the templates it gave by where their files
    /// are.
    pub files: Vec<(String, String)>,
}

/// A template of a tree's own, read from what a Treefile evaluates to.
///
/// - Its text is said, as `text`, or is in a file beside the Treefile, at
///   `source`: one of the two. A file is read from `beside`, and what was
///   read is put with `files`. Where it is has no `..` in it and does not
///   begin at the root, so that it is beside the Treefile and is kept with
///   it.
/// - Its package is said with its publisher.
fn read_template(
    value: Value,
    beside: Option<&Path>,
    files: &mut Vec<(String, String)>,
) -> Result<TreeTemplate> {
    let mut fields = Fields::new(value, "a template")?;
    let package = fields
        .string("package")?
        .ok_or_else(|| invalid("`package` is required in a template"))?;
    let package: PackageName = package.parse().map_err(|_| {
        invalid(format!(
            "the package {package:?} of a template must be said with its publisher, as publisher/name"
        ))
    })?;
    let name = fields
        .string("name")?
        .ok_or_else(|| invalid("`name` is required in a template"))?;
    Template::check_name(&name).map_err(|error| invalid(error.to_string()))?;
    let what = format!("the template {name} of {package}");
    let text = match (fields.string("text")?, fields.string("source")?) {
        (Some(text), None) => text,
        (None, Some(source)) => {
            let apart = Path::new(&source);
            let inside = !source.is_empty()
                && apart.is_relative()
                && apart
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)));
            if !inside {
                return Err(invalid(format!(
                    "the `source` of {what}, {source:?}, must be a file beside the Treefile or beneath where it is"
                )));
            }
            let Some(beside) = beside else {
                return Err(invalid(format!(
                    "{what} is given by where its file is, {source:?}, and there is nowhere to read it from"
                )));
            };
            let at = beside.join(apart);
            let text = std::fs::read_to_string(&at).map_err(|error| {
                invalid(format!(
                    "the file of {what}, {}, cannot be read: {error}",
                    at.display()
                ))
            })?;
            files.push((source, text.clone()));
            text
        }
        (Some(_), Some(_)) => {
            return Err(invalid(format!(
                "{what} says both `text` and `source`: it is to say one"
            )));
        }
        (None, None) => {
            return Err(invalid(format!(
                "{what} says neither `text` nor `source`: it is to say one"
            )));
        }
    };
    let path = fields
        .string("path")?
        .map(|path| path.parse::<TreePath>())
        .transpose()?;
    // The bits that make what is written run as its owner, and the like,
    // are a package's to say, which is signed: a Treefile is not, and what
    // it writes in a tree that root owns would be root's.
    let mode = fields
        .number("mode", 0o777)?
        .map(|bits| format!("{bits:04o}").parse::<Mode>())
        .transpose()?;
    let owner = fields
        .string("owner")?
        .map(|owner| owner.parse::<Owner>())
        .transpose()?;
    let group = fields
        .string("group")?
        .map(|group| group.parse::<Owner>())
        .transpose()?;
    fields.finish()?;
    Ok(TreeTemplate {
        package,
        name,
        text,
        path,
        mode,
        owner,
        group,
    })
}

/// A template of a tree's own as a Treefile evaluates to one, with its text
/// said.
fn template_value(template: &TreeTemplate) -> Value {
    let mut one = Map::new();
    one.insert("package".into(), template.package.to_string().into());
    one.insert("name".into(), template.name.clone().into());
    one.insert("text".into(), template.text.clone().into());
    if let Some(path) = &template.path {
        one.insert("path".into(), path.to_string().into());
    }
    if let Some(mode) = template.mode {
        one.insert("mode".into(), mode.bits().into());
    }
    if let Some(owner) = &template.owner {
        one.insert("owner".into(), owner.as_str().into());
    }
    if let Some(group) = &template.group {
        one.insert("group".into(), group.as_str().into());
    }
    Value::Object(one)
}

/// What a Treefile says the tree is told, read from what it evaluates to: a
/// mapping of namespaces, each a mapping of names to values.
///
/// - A string, an integer, a number and a Boolean are settings of that
///   kind. Anything else, a listing say, is `other`, and its value is JSON.
/// - What is null is not said.
fn read_config(told: Option<Value>) -> Result<BTreeMap<String, Vec<Setting>>> {
    let mut config = BTreeMap::new();
    let namespaces = match told {
        None => return Ok(config),
        Some(Value::Object(namespaces)) => namespaces,
        Some(_) => return Err(invalid("`config` in the Treefile must be a mapping")),
    };
    for (namespace, said) in namespaces {
        if !plain(&namespace, false) {
            return Err(invalid(format!(
                "{namespace:?} is not a namespace: letters, digits, `-` and `_`"
            )));
        }
        if RESERVED.contains(&namespace.as_str()) {
            return Err(invalid(format!(
                "the namespace `{namespace}` is the tree's own, and is not said in a Treefile"
            )));
        }
        let settings = match said {
            Value::Object(settings) => settings,
            // one with nothing said of it evaluates to no members at all
            Value::Array(none) if none.is_empty() => Map::new(),
            _ => {
                return Err(invalid(format!(
                    "the namespace `{namespace}` must be settings, each by its name"
                )));
            }
        };
        let mut all = Vec::new();
        for (name, value) in settings {
            if !plain(&name, true) {
                return Err(invalid(format!(
                    "{name:?} in the namespace `{namespace}` is not a name: letters, digits, `-`, `_` and `.`"
                )));
            }
            let (kind, value) = match value {
                Value::Null => continue,
                Value::String(text) => ("String", text),
                Value::Bool(said) => ("Boolean", said.to_string()),
                Value::Number(number) if number.is_i64() || number.is_u64() => {
                    ("Int", number.to_string())
                }
                Value::Number(number) => {
                    let written = number.as_f64().unwrap_or_default().to_string();
                    let written = match written.contains('.') {
                        true => written,
                        false => format!("{written}.0"),
                    };
                    ("Float", written)
                }
                other => ("other", other.to_string()),
            };
            all.push(Setting {
                name,
                kind: kind.to_string(),
                value,
            });
        }
        all.sort();
        config.insert(namespace, all);
    }
    Ok(config)
}

/// Whether `text` is letters, digits, `-` and `_`, and with `dot` a `.` too,
/// and is not nothing.
fn plain(text: &str, dot: bool) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_') || (dot && c == '.'))
}

/// Whether a Treefile may say the namespace: it is a namespace, and is not
/// one of the tree's own.
fn namespace_may_be_said(namespace: &str) -> Result<()> {
    if !plain(namespace, false) {
        return Err(invalid(format!(
            "{namespace:?} is not a namespace: letters, digits, `-` and `_`"
        )));
    }
    if RESERVED.contains(&namespace) {
        return Err(invalid(format!(
            "the namespace `{namespace}` is the tree's own, and is not said in a Treefile"
        )));
    }
    Ok(())
}

/// Whether a Treefile may say a setting of the name in the namespace.
fn name_may_be_said(namespace: &str, name: &str) -> Result<()> {
    match plain(name, true) {
        true => Ok(()),
        false => Err(invalid(format!(
            "{name:?} in the namespace `{namespace}` is not a name: letters, digits, `-`, `_` and `.`"
        ))),
    }
}

/// A setting's value as a Treefile evaluates to it.
pub(crate) fn setting_value(setting: &Setting) -> Value {
    let parsed = || serde_json::from_str::<Value>(&setting.value).ok();
    match setting.kind.as_str() {
        "String" => Some(Value::from(setting.value.clone())),
        "Boolean" => setting.value.parse::<bool>().ok().map(Value::from),
        // one over the most a signed one can be is an integer still
        "Int" => (setting.value.parse::<i64>().ok().map(Value::from))
            .or_else(|| setting.value.parse::<u64>().ok().map(Value::from)),
        "Float" => setting.value.parse::<f64>().ok().map(Value::from),
        _ => parsed(),
    }
    // what is not what its kind says is said as the text it is
    .unwrap_or_else(|| Value::from(setting.value.clone()))
}

/// The words Pkl keeps for itself, and those it keeps for later: none is a
/// name as it is.
pub const KEYWORDS: [&str; 43] = [
    "abstract",
    "amends",
    "as",
    "case",
    "class",
    "const",
    "delete",
    "else",
    "extends",
    "external",
    "false",
    "fixed",
    "for",
    "function",
    "hidden",
    "if",
    "import",
    "in",
    "is",
    "let",
    "local",
    "module",
    "new",
    "nothing",
    "null",
    "open",
    "out",
    "outer",
    "override",
    "protected",
    "read",
    "record",
    "super",
    "switch",
    "this",
    "throw",
    "trace",
    "true",
    "typealias",
    "unknown",
    "vararg",
    "when",
    "_",
];

/// A name as a member of an object is written: as it is where it is a
/// name Pkl takes, and between backticks where it is not, or is a word Pkl
/// keeps for itself.
pub(crate) fn member(name: &str) -> String {
    let mut chars = name.chars();
    let plain = chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    match plain && !KEYWORDS.contains(&name) {
        true => name.to_string(),
        false => format!("`{name}`"),
    }
}

/// A value as Pkl writes one: a listing and a mapping are new ones, with
/// what they hold written the same way.
pub(crate) fn written(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(said) => said.to_string(),
        Value::Number(number) if number.is_i64() || number.is_u64() => number.to_string(),
        Value::Number(number) => {
            let written = number.as_f64().unwrap_or_default().to_string();
            match written.contains('.') {
                true => written,
                false => format!("{written}.0"),
            }
        }
        Value::String(text) => quoted(text),
        Value::Array(values) => {
            let inner: Vec<String> = values.iter().map(written).collect();
            match inner.is_empty() {
                true => "new Listing {}".to_string(),
                false => format!("new Listing {{ {} }}", inner.join("; ")),
            }
        }
        Value::Object(values) => {
            let inner: Vec<String> = values
                .iter()
                .map(|(name, value)| format!("[{}] = {}", quoted(name), written(value)))
                .collect();
            match inner.is_empty() {
                true => "new Mapping {}".to_string(),
                false => format!("new Mapping {{ {} }}", inner.join("; ")),
            }
        }
    }
}

/// A repository as a Treefile evaluates to one, with what is as it is where
/// it is not said left out.
fn repository_value(entry: &TrustEntry) -> Value {
    let mut one = Map::new();
    one.insert("address".into(), entry.address.to_string().into());
    rest_of(&mut one, entry);
    Value::Object(one)
}

/// A repository that is given by its short name as a Treefile evaluates to
/// one: its `name`, and no `address`.
fn named_value(named: &NamedRepository) -> Value {
    let mut one = Map::new();
    one.insert("name".into(), named.name.to_string().into());
    // where it is is not said, and is not written
    rest_of(&mut one, &named.at(nowhere(&named.name)));
    Value::Object(one)
}

/// An address that stands for where a repository that is given by its
/// short name is, for as long as only the rest of its entry is wanted. It
/// is never kept and never opened.
fn nowhere(name: &RepositoryName) -> Address {
    format!("file:///{name}")
        .parse()
        .expect("a publisher and a name are an address's end")
}

/// What a repository has besides where it is or what it is called.
fn rest_of(one: &mut Map<String, Value>, entry: &TrustEntry) {
    if let Some(publish) = &entry.publish {
        one.insert("publish".into(), publish.to_string().into());
    }
    one.insert(
        "channels".into(),
        entry
            .channels
            .iter()
            .map(|channel| Value::from(channel.to_string()))
            .collect(),
    );
    if entry.priority != 0 {
        one.insert("priority".into(), entry.priority.into());
    }
    if entry.prune != 0 {
        one.insert("prune".into(), entry.prune.into());
    }
    if !entry.enabled {
        one.insert("enabled".into(), false.into());
    }
    if let Some(name) = &entry.fetch_credential {
        one.insert("fetchCredential".into(), name.clone().into());
    }
    if let Some(name) = &entry.publish_credential {
        one.insert("publishCredential".into(), name.clone().into());
    }
}

/// The error for a value that was given by a name that is no property of
/// any of the Treefiles whose properties are `known`.
pub fn unknown_property(name: &str, known: &[Property]) -> Error {
    let mut has: Vec<&str> = known.iter().map(|one| one.name.as_str()).collect();
    has.sort_unstable();
    has.dedup();
    invalid(match has.is_empty() {
        true => format!("the Treefile takes no properties, and was given {name}"),
        false => format!(
            "the Treefile has no property {name}: it has {}",
            has.join(", ")
        ),
    })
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
        Ok(Treefile::read_whole(evaluated, path.parent())?.0)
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
                runtime: about.get("runtime") == Some(&Value::Bool(true)),
                about: text("about").map(|said| said.trim().to_string()),
            });
        }
        // A value that is given when a tree is configured is an option of
        // a command that is run where the tree is, and is seen by whoever
        // lists what runs there: so one that is not to be shown is not
        // given so.
        if let Some(both) = properties
            .iter()
            .find(|property| property.runtime && property.sensitive)
        {
            return Err(invalid(format!(
                "the property {} is marked both @Runtime and @Sensitive: one that is sensitive is not given when a tree is configured",
                both.name
            )));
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
        Ok(Treefile::evaluate_with(path, &properties, values)?.0)
    }

    /// Evaluate the Treefile at `path`, whose properties are `properties`,
    /// with `values`: what it says, and what its properties came to.
    fn evaluate_with(
        path: &Path,
        properties: &[Property],
        values: &BTreeMap<String, String>,
    ) -> Result<Read> {
        let evaluated = match values.is_empty() {
            true => schema::evaluate(
                path,
                schema::Options {
                    what: "the Treefile",
                    ..schema::Options::default()
                },
            )?,
            false => evaluate_beside(&amending_module(&file_uri(path)?, properties, values)?)?,
        };
        Treefile::read_whole(evaluated, path.parent())
    }

    /// Evaluate the Treefile at `path` for a tree that kept `kept` from the
    /// last time one was applied to it, with `given` now, each by the name
    /// it is given by.
    ///
    /// - A property has the value that is given. Where none is, it has the
    ///   one the tree kept, and where the tree kept none, its default.
    /// - What is given or kept for a property the Treefile does not have is
    ///   not used, and is not kept again: so the same values are given to
    ///   each of several Treefiles, and each takes its own.
    /// - The value of a property that is sensitive is not kept: it is given
    ///   each time, or is its default, and where it is not given that is
    ///   warned of.
    ///
    /// # Errors
    ///
    /// As [`Treefile::load_with`], but that a name that is no property of
    /// the Treefile is no error here: see [`unknown_property`].
    pub fn resolve(
        path: &Path,
        kept: &[Setting],
        given: &BTreeMap<String, String>,
    ) -> Result<Evaluated> {
        Treefile::resolve_saying(path, kept, given, true)
    }

    /// [`Treefile::resolve`], with a sensitive property that is not given
    /// warned of only where `warn`: what is evaluated a second time to be
    /// looked at does not say it twice.
    pub(crate) fn resolve_saying(
        path: &Path,
        kept: &[Setting],
        given: &BTreeMap<String, String>,
        warn: bool,
    ) -> Result<Evaluated> {
        let properties = Treefile::properties(path)?;
        let mut values = BTreeMap::new();
        for property in &properties {
            let value = given.get(&property.name).cloned().or_else(|| {
                kept.iter()
                    .find(|setting| setting.name == property.name)
                    .map(|setting| setting.value.clone())
            });
            if let Some(value) = value {
                values.insert(property.name.clone(), value);
            }
        }
        // A value that is sensitive is not kept, so one that is not given
        // is its default, whatever it was the last time: that is said, since
        // nothing else would show it.
        for property in &properties {
            if warn && property.sensitive && !values.contains_key(&property.name) {
                log::warn!(
                    "the Treefile's property `{}` is sensitive, and is not remembered by the tree: it was not given, so its default is used",
                    property.name
                );
            }
        }
        let (file, came_to, files) = Treefile::evaluate_with(path, &properties, &values)?;
        let open = properties.iter().filter(|property| !property.sensitive);
        let given = open
            .clone()
            .filter_map(|property| {
                Some(Setting {
                    name: property.name.clone(),
                    kind: property.kind.as_str().to_string(),
                    value: values.get(&property.name)?.clone(),
                })
            })
            .collect();
        let resolved = open
            .filter_map(|property| {
                Some(Setting {
                    name: property.name.clone(),
                    kind: property.kind.as_str().to_string(),
                    value: property.said(came_to.get(&property.member)?)?,
                })
            })
            .collect();
        Ok(Evaluated {
            file,
            properties,
            values,
            given,
            resolved,
            files,
        })
    }

    /// Lay `over` over this: what a Treefile that is applied as a layer
    /// does to what was said before it.
    ///
    /// - A package this has not is added after those it has, and one it
    ///   has is asked for as `over` asks.
    /// - A repository this has not is added after those it has, and one it
    ///   has is replaced whole: by where it is or by its short name, as
    ///   `over` gives it, whichever way this gave it.
    /// - `security` and `history` are `over`'s where it says them.
    /// - `os` and `arch` are `over`'s where this does not say them.
    /// - A template of the tree's own is added, and is in the place of one
    ///   of the same package and name, whole.
    /// - A namespace of what the tree is told that this has not is added,
    ///   and in one it has, a setting is added or is in the place of the
    ///   one of its name.
    ///
    /// Nothing is taken away.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidPlatform`] where both say an operating system or an
    /// architecture, and not the same one, with nothing changed.
    pub fn merge(&mut self, over: &Treefile) -> Result<()> {
        let differs = matches!((self.os, over.os), (Some(a), Some(b)) if a != b)
            || matches!((self.arch, over.arch), (Some(a), Some(b)) if a != b);
        if differs {
            let said = |os: Option<Os>, arch: Option<Arch>| {
                let text = |one: Option<String>| one.unwrap_or_else(|| "any".to_string());
                format!(
                    "{}-{}",
                    text(os.map(|os| os.to_string())),
                    text(arch.map(|arch| arch.to_string()))
                )
            };
            return Err(Error::InvalidPlatform(
                said(over.os, over.arch),
                "a Treefile that is laid over another must be for the same platform",
            ));
        }
        self.os = self.os.or(over.os);
        self.arch = self.arch.or(over.arch);
        self.security = over.security.or(self.security);
        self.history = over.history.or(self.history);
        for entry in &over.repositories {
            let name = entry.repository();
            // however it was given before, it is given by where it is now
            self.named.retain(|held| held.name != name);
            match self
                .repositories
                .iter_mut()
                .find(|held| held.repository() == name)
            {
                Some(held) => *held = entry.clone(),
                None => self.repositories.push(entry.clone()),
            }
        }
        for named in &over.named {
            self.repositories
                .retain(|held| held.repository() != named.name);
            match self.named.iter_mut().find(|held| held.name == named.name) {
                Some(held) => *held = named.clone(),
                None => self.named.push(named.clone()),
            }
        }
        for request in &over.packages {
            match self
                .packages
                .iter_mut()
                .find(|held| held.reference == request.reference)
            {
                Some(held) => *held = request.clone(),
                None => self.packages.push(request.clone()),
            }
        }
        for template in &over.templates {
            self.templates
                .retain(|held| (&held.package, &held.name) != (&template.package, &template.name));
            self.templates.push(template.clone());
        }
        self.templates.sort();
        for (namespace, settings) in &over.config {
            let held = self.config.entry(namespace.clone()).or_default();
            for setting in settings {
                held.retain(|was| was.name != setting.name);
                held.push(setting.clone());
            }
            held.sort();
        }
        Ok(())
    }

    /// The entries of a trust list that this says: those it gives by
    /// where they are, and then those it gives by their short names, each
    /// as one that was added by its short name is, with where it is.
    ///
    /// - One that the tree has by its short name already, among `held`, is
    ///   where the tree last found it: nothing is looked up for it, and
    ///   where it is now is found when the tree next reaches it.
    /// - Any other is found now, by `find`, which looks up its publisher's
    ///   records: as adding one by its short name does.
    ///
    /// # Errors
    ///
    /// What `find` gives, and [`Error::InvalidRequest`] where one is to be
    /// found and `security` is `offline`, which looks nothing up.
    pub fn entries(
        &self,
        held: &[TrustEntry],
        security: Security,
        find: &mut dyn FnMut(&RepositoryName) -> Result<Address>,
    ) -> Result<Vec<TrustEntry>> {
        let mut entries = self.repositories.clone();
        for named in &self.named {
            let has = held
                .iter()
                .find(|entry| entry.shorthand && entry.repository() == named.name);
            let address = match has {
                Some(entry) => entry.address.clone(),
                None if security == Security::Offline => {
                    return Err(Error::InvalidRequest(
                        named.name.to_string(),
                        "a repository is added by its short name by looking up where it is, which is not \
                         done with the security `offline`: give its address instead",
                    ));
                }
                None => find(&named.name)?,
            };
            entries.push(named.at(address));
        }
        Ok(entries)
    }

    /// The entries of a trust list that this says, for a tree that is not
    /// there yet: as [`Treefile::entries`], with each repository that is
    /// given by its short name found through `remote`. With them are the
    /// records that were looked up, each publisher's once, which the tree
    /// is given when it is made: [`Tree::set_repository_records`].
    ///
    /// [`Tree::set_repository_records`]: crate::tree::Tree::set_repository_records
    pub fn found_entries(
        &self,
        remote: &dyn crate::tree::Remote,
        security: Security,
    ) -> Result<(Vec<TrustEntry>, RepositoryRecords)> {
        let mut records = RepositoryRecords::new();
        let entries = self.entries(&[], security, &mut |name: &RepositoryName| {
            let publisher = &name.publisher;
            if !records.contains_key(publisher) {
                let looked_up = crate::tree::repository_records(remote, publisher)?;
                records.insert(publisher.clone(), looked_up);
            }
            let records = records.get(publisher).map_or(&[][..], Vec::as_slice);
            crate::repository::find(name, records)
        })?;
        Ok((entries, records))
    }

    /// A Treefile that says nothing.
    pub fn empty() -> Treefile {
        Treefile {
            os: None,
            arch: None,
            security: None,
            history: None,
            repositories: Vec::new(),
            named: Vec::new(),
            packages: Vec::new(),
            config: BTreeMap::new(),
            templates: Vec::new(),
        }
    }

    /// This as a Treefile evaluates to: what [`Treefile::from_value`]
    /// reads. What is not said, and what a repository has that is as it is
    /// where it is not said, is left out.
    pub fn to_value(&self) -> Value {
        let mut whole = Map::new();
        let mut put = |name: &str, value: Option<Value>| {
            if let Some(value) = value {
                whole.insert(name.to_string(), value);
            }
        };
        put("os", self.os.map(|os| os.to_string().into()));
        put("arch", self.arch.map(|arch| arch.to_string().into()));
        put("security", self.security.map(|said| said.as_str().into()));
        put("history", self.history.map(Value::from));
        put(
            "repositories",
            // those that are given by where they are, and then those that
            // are given by their short names: their order says nothing
            Some(
                self.repositories
                    .iter()
                    .map(repository_value)
                    .chain(self.named.iter().map(named_value))
                    .collect(),
            ),
        );
        put(
            "packages",
            Some(
                self.packages
                    .iter()
                    .map(|request| Value::from(request.to_string()))
                    .collect(),
            ),
        );
        if !self.templates.is_empty() {
            whole.insert(
                "templates".to_string(),
                self.templates.iter().map(template_value).collect(),
            );
        }
        if !self.config.is_empty() {
            let told: Map<String, Value> = self
                .config
                .iter()
                .map(|(namespace, settings)| {
                    let said: Map<String, Value> = settings
                        .iter()
                        .map(|setting| (setting.name.clone(), setting_value(setting)))
                        .collect();
                    (namespace.clone(), Value::Object(said))
                })
                .collect();
            whole.insert("config".to_string(), Value::Object(told));
        }
        Value::Object(whole)
    }

    /// What [`Treefile::to_value`] gave, read by the rules a file is.
    ///
    /// # Errors
    ///
    /// As [`Treefile::load`], but [`Error::Pkl`].
    pub fn from_value(value: Value) -> Result<Treefile> {
        Treefile::read(value)
    }

    /// This as a Treefile is written: one that amends the schema and says
    /// each thing outright, which evaluates to this. `properties` are what
    /// the properties of the Treefiles this is from came to, and are said
    /// in a comment: nothing in what is written reads them.
    pub fn to_pkl(&self, properties: &[Setting]) -> String {
        let mut out = String::from("amends \"orbital:/treefile.pkl\"\n");
        if !properties.is_empty() {
            out.push_str("\n// What the properties of the Treefiles this is from came to:\n");
            for property in properties {
                let value = match property.kind.as_str() {
                    "String" => quoted(&property.value),
                    _ => property.value.clone(),
                };
                out.push_str(&format!("//   {} = {value}\n", property.name));
            }
        }
        let settings: Vec<String> = [
            self.os
                .map(|os| format!("os = {}", quoted(&os.to_string()))),
            self.arch
                .map(|arch| format!("arch = {}", quoted(&arch.to_string()))),
            self.security
                .map(|said| format!("security = {}", quoted(said.as_str()))),
            self.history.map(|count| format!("history = {count}")),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !settings.is_empty() {
            out.push('\n');
            for line in settings {
                out.push_str(&line);
                out.push('\n');
            }
        }
        // each as it was given, and the rest of what its entry has
        let given = self
            .repositories
            .iter()
            .map(|entry| {
                let address = quoted(&entry.address.to_string());
                (format!("    address = {address}\n"), entry.clone())
            })
            .chain(self.named.iter().map(|named| {
                let name = quoted(&named.name.to_string());
                (
                    format!("    name = {name}\n"),
                    named.at(nowhere(&named.name)),
                )
            }))
            .collect::<Vec<_>>();
        match given.is_empty() {
            true => out.push_str("\nrepositories {}\n"),
            false => {
                out.push_str("\nrepositories {\n");
                for (given, entry) in &given {
                    out.push_str("  new {\n");
                    out.push_str(given);
                    if let Some(publish) = &entry.publish {
                        out.push_str(&format!("    publish = {}\n", quoted(&publish.to_string())));
                    }
                    out.push_str("    channels {\n");
                    for channel in &entry.channels {
                        out.push_str(&format!("      {}\n", quoted(channel.as_ref())));
                    }
                    out.push_str("    }\n");
                    if entry.priority != 0 {
                        out.push_str(&format!("    priority = {}\n", entry.priority));
                    }
                    if entry.prune != 0 {
                        out.push_str(&format!("    prune = {}\n", entry.prune));
                    }
                    if !entry.enabled {
                        out.push_str("    enabled = false\n");
                    }
                    if let Some(name) = &entry.fetch_credential {
                        out.push_str(&format!("    fetchCredential = {}\n", quoted(name)));
                    }
                    if let Some(name) = &entry.publish_credential {
                        out.push_str(&format!("    publishCredential = {}\n", quoted(name)));
                    }
                    out.push_str("  }\n");
                }
                out.push_str("}\n");
            }
        }
        match self.packages.is_empty() {
            true => out.push_str("\npackages {}\n"),
            false => {
                out.push_str("\npackages {\n");
                for request in &self.packages {
                    out.push_str(&format!("  {}\n", quoted(&request.to_string())));
                }
                out.push_str("}\n");
            }
        }
        if !self.templates.is_empty() {
            out.push_str("\ntemplates {\n");
            for template in &self.templates {
                out.push_str("  new {\n");
                out.push_str(&format!(
                    "    package = {}\n",
                    quoted(&template.package.to_string())
                ));
                out.push_str(&format!("    name = {}\n", quoted(&template.name)));
                if let Some(path) = &template.path {
                    out.push_str(&format!("    path = {}\n", quoted(path.as_str())));
                }
                if let Some(mode) = template.mode {
                    out.push_str(&format!("    mode = 0o{:o}\n", mode.bits()));
                }
                if let Some(owner) = &template.owner {
                    out.push_str(&format!("    owner = {}\n", quoted(owner.as_str())));
                }
                if let Some(group) = &template.group {
                    out.push_str(&format!("    group = {}\n", quoted(group.as_str())));
                }
                out.push_str(&format!("    text = {}\n", quoted(&template.text)));
                out.push_str("  }\n");
            }
            out.push_str("}\n");
        }
        if !self.config.is_empty() {
            out.push_str("\nconfig {\n");
            for (namespace, settings) in &self.config {
                match settings.is_empty() {
                    true => out.push_str(&format!("  [{}] {{}}\n", quoted(namespace))),
                    false => {
                        out.push_str(&format!("  [{}] {{\n", quoted(namespace)));
                        for setting in settings {
                            out.push_str(&format!(
                                "    {} = {}\n",
                                member(&setting.name),
                                written(&setting_value(setting))
                            ));
                        }
                        out.push_str("  }\n");
                    }
                }
            }
            out.push_str("}\n");
        }
        out
    }

    /// What an evaluated Treefile says.
    pub(crate) fn read(evaluated: Value) -> Result<Treefile> {
        Ok(Treefile::read_whole(evaluated, None)?.0)
    }

    /// What an evaluated Treefile says, and what its properties came to,
    /// each by the name of its member.
    ///
    /// A template that is given by where its file is has its text read from
    /// beside the Treefile, `beside`: what was read is given too, each
    /// where it was and its text. With nowhere to read from, one that is
    /// given so is an error.
    fn read_whole(evaluated: Value, beside: Option<&Path>) -> Result<Read> {
        let mut fields = Fields::new(evaluated, "the Treefile")?;
        // what it was given is in what it says by now
        let came_to = match fields.take("properties") {
            Some(Value::Object(members)) => members,
            _ => Map::new(),
        };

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
            None => None,
            Some("default") => Some(Security::Default),
            Some("offline") => Some(Security::Offline),
            Some(other) => {
                return Err(invalid(format!(
                    "`security` must be `default` or `offline`, found {other:?}"
                )));
            }
        };
        let history = fields
            .number("history", u64::from(u16::MAX))?
            .map(|count| count as u16);

        let mut repositories: Vec<TrustEntry> = Vec::new();
        let mut named: Vec<NamedRepository> = Vec::new();
        for value in fields.array("repositories")? {
            let mut fields = Fields::new(value, "a repository")?;
            // by where it is or by its short name: one of the two
            let (address, by_name): (Address, Option<RepositoryName>) = match (
                fields.string("address")?,
                fields.string("name")?,
            ) {
                (Some(_), Some(name)) => {
                    return Err(invalid(format!(
                        "repository {name} is given both an `address` and a `name`: a repository is given by where it is or by its short name, and not both"
                    )));
                }
                (None, None) => {
                    return Err(invalid(
                        "a repository is given an `address`, where it is, or a `name`, its short name `publisher/reponame`",
                    ));
                }
                (None, Some(name)) => {
                    let name: RepositoryName = name.parse().map_err(|_| {
                        invalid(format!(
                            "the `name` of a repository is its short name, `publisher/reponame`: {name:?} is not one"
                        ))
                    })?;
                    (nowhere(&name), Some(name))
                }
                (Some(address), None) => (address.parse()?, None),
            };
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
            let listed = repositories
                .iter()
                .map(TrustEntry::repository)
                .chain(named.iter().map(|other| other.name.clone()))
                .any(|other| other == entry.repository());
            if listed {
                return Err(invalid(format!(
                    "repository {} is listed more than once",
                    entry.repository()
                )));
            }
            match by_name {
                Some(name) => named.push(NamedRepository {
                    name,
                    publish: entry.publish,
                    channels: entry.channels,
                    priority: entry.priority,
                    prune: entry.prune,
                    enabled: entry.enabled,
                    fetch_credential: entry.fetch_credential,
                    publish_credential: entry.publish_credential,
                }),
                None => repositories.push(entry),
            }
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
        let config = read_config(fields.take("config"))?;
        let mut files = Vec::new();
        let mut templates = Vec::new();
        for value in fields.array("templates")? {
            templates.push(read_template(value, beside, &mut files)?);
        }
        templates.sort();
        files.sort();
        files.dedup();
        fields.finish()?;

        let file = Treefile {
            os,
            arch,
            security,
            history,
            repositories,
            named,
            packages,
            config,
            templates,
        };
        file.validate()?;
        Ok((file, came_to, files))
    }

    /// Whether this is what a Treefile may say, by the rules a file is
    /// read by. One that was read is; one that a program made may not be,
    /// and is looked at before anything is done with it.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidTreefile`] for a platform that is `all`, a
    /// repository or a package that is listed twice, a package that is
    /// named without its publisher, and a namespace or a setting of what
    /// the tree is told that a Treefile may not say; [`Error::InvalidPlatform`] for an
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
        for named in &self.named {
            named.validate()?;
            if !repositories.insert(named.name.clone()) {
                return Err(invalid(format!(
                    "repository {} is listed more than once: a repository is given once, by where it is or by its short name",
                    named.name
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
        let mut named = BTreeSet::new();
        for template in &self.templates {
            Template::check_name(&template.name).map_err(|error| invalid(error.to_string()))?;
            if template.mode.is_some_and(|mode| mode.bits() > 0o777) {
                return Err(invalid(format!(
                    "the template {} of {} has a mode over 0o777: a tree's own template does not set the set-user-id, set-group-id or sticky bits",
                    template.name, template.package
                )));
            }
            if !named.insert((&template.package, &template.name)) {
                return Err(invalid(format!(
                    "the template {} of {} is said more than once",
                    template.name, template.package
                )));
            }
        }
        for (namespace, settings) in &self.config {
            namespace_may_be_said(namespace)?;
            let mut names = BTreeSet::new();
            for setting in settings {
                name_may_be_said(namespace, &setting.name)?;
                if !names.insert(&setting.name) {
                    return Err(invalid(format!(
                        "{} is said more than once in the namespace `{namespace}`",
                        setting.name
                    )));
                }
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
            security: self.security.unwrap_or(Security::Default),
            history: self.history.unwrap_or(HISTORY),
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
