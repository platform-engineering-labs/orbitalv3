//! What a package contains: directories, files, symlinks, templates, and
//! signatures.

use crate::{
    Error, Result, has_control,
    json::{self, Fields, ObjectWriter, Value},
};
use opki::{Digest, Envelope, KeyId};
use std::{fmt, str::FromStr};

/// The longest a path or a symlink target may be, in bytes.
const MAX_PATH: usize = 4096;
/// The longest an owner or group name may be, in bytes.
const MAX_OWNER: usize = 255;
/// The longest a template's name may be, in characters.
const MAX_TEMPLATE_NAME: usize = 64;

/// A place inside a tree: `bin/ops`.
///
/// Relative, with components separated by `/`, none of them empty, `.` or
/// `..`. So a path cannot name anything outside the tree it is joined to.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TreePath(String);

impl TreePath {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The paths of the directories this one is in, outermost first: for
    /// `a/b/c`, `a` and then `a/b`.
    pub fn ancestors(&self) -> impl Iterator<Item = &str> {
        self.0.match_indices('/').map(|(index, _)| &self.0[..index])
    }
}

impl FromStr for TreePath {
    type Err = Error;

    fn from_str(text: &str) -> Result<TreePath> {
        let bad = |why| Error::InvalidPath(text.to_string(), why);
        if text.is_empty() {
            return Err(bad("must not be empty"));
        }
        if text.len() > MAX_PATH {
            return Err(bad("must not be longer than 4096 bytes"));
        }
        if has_control(text) {
            return Err(bad("must not contain a control character"));
        }
        for component in text.split('/') {
            match component {
                "" => {
                    return Err(bad(
                        "has an empty component: leading, trailing and doubled '/' are not allowed",
                    ));
                }
                "." | ".." => return Err(bad("must not have a '.' or '..' component")),
                _ => {}
            }
        }
        Ok(TreePath(text.to_string()))
    }
}

impl fmt::Display for TreePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where a symlink points. Not checked beyond being there: it may be absolute,
/// and may lead out of the tree.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Target(String);

impl Target {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Target {
    type Err = Error;

    fn from_str(text: &str) -> Result<Target> {
        let bad = |why| Error::InvalidPath(text.to_string(), why);
        if text.is_empty() {
            return Err(bad("a symlink target must not be empty"));
        }
        if text.len() > MAX_PATH {
            return Err(bad("a symlink target must not be longer than 4096 bytes"));
        }
        if has_control(text) {
            return Err(bad("a symlink target must not contain a control character"));
        }
        Ok(Target(text.to_string()))
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A user or group, by name.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Owner(String);

impl Owner {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Owner {
    type Err = Error;

    fn from_str(text: &str) -> Result<Owner> {
        let bad = |why| Error::InvalidOwner(text.to_string(), why);
        if text.is_empty() {
            return Err(bad("must not be empty"));
        }
        if text.len() > MAX_OWNER {
            return Err(bad("must not be longer than 255 bytes"));
        }
        if has_control(text) || text.contains(['/', ':']) {
            return Err(bad("must not contain a control character, '/' or ':'"));
        }
        Ok(Owner(text.to_string()))
    }
}

impl fmt::Display for Owner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Permission bits, written as four octal digits: `0755`.
///
/// The first digit holds the set-user-id, set-group-id and sticky bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Mode(u16);

impl Mode {
    /// A mode from its bits, or `None` if any bit above `0o7777` is set.
    pub fn new(bits: u16) -> Option<Mode> {
        (bits <= 0o7777).then_some(Mode(bits))
    }

    pub fn bits(self) -> u16 {
        self.0
    }
}

impl FromStr for Mode {
    type Err = Error;

    fn from_str(text: &str) -> Result<Mode> {
        let digits = text.as_bytes();
        if digits.len() != 4 || !digits.iter().all(|b| (b'0'..=b'7').contains(b)) {
            return Err(Error::InvalidMode(text.to_string()));
        }
        Ok(Mode(digits.iter().fold(0u16, |bits, digit| {
            bits << 3 | u16::from(digit - b'0')
        })))
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04o}", self.0)
    }
}

/// A directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dir {
    pub path: TreePath,
    pub owner: Owner,
    pub group: Owner,
    pub mode: Mode,
}

/// A regular file, and where its contents are in the package's payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: TreePath,
    pub owner: Owner,
    pub group: Owner,
    pub mode: Mode,
    /// The digest of the file's contents.
    pub digest: Digest,
    /// Where the contents start in the payload.
    pub offset: u64,
    /// How many bytes the contents take in the payload.
    pub csize: u64,
    /// How many bytes the file has.
    pub size: u64,
}

/// A symbolic link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymLink {
    pub path: TreePath,
    pub owner: Owner,
    pub group: Owner,
    pub target: Target,
}

/// A file that is written when a tree is configured, from a template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    /// Where what is written goes in a tree.
    pub path: TreePath,
    pub owner: Owner,
    pub group: Owner,
    pub mode: Mode,
    /// What the template is called: a tree may put its own in the place of one by its name.
    pub name: String,
    /// The template: a file of this package, by where it is in a tree:
    /// `share/app/server.conf.otpl`.
    pub source: TreePath,
}

impl Template {
    /// Whether `name` may be what a template is called: 1 to 64 characters,
    /// each a letter, a digit, `-`, `_` or `.`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidAction`] if it is not.
    pub fn check_name(name: &str) -> Result<()> {
        let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        if name.is_empty() || name.len() > MAX_TEMPLATE_NAME || !name.chars().all(allowed) {
            return Err(Error::InvalidAction(format!(
                "the template name {name:?} must be 1 to 64 characters, each a letter, a digit, '-', '_' or '.'"
            )));
        }
        Ok(())
    }
}

/// A publisher's signature over a package: one opki envelope over the header
/// and one over the whole manifest, made with the same key at the same time.
///
/// It is written with what the two share stated once, and the digest and
/// signature of each under `header` and `manifest`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    header: Envelope,
    manifest: Envelope,
}

impl Signature {
    /// # Errors
    ///
    /// If the two envelopes were not made with the same key at the same
    /// time: a signature states its key and its time once, for both.
    pub fn new(header: Envelope, manifest: Envelope) -> Result<Signature> {
        if header.key_id != manifest.key_id
            || header.alg != manifest.alg
            || header.signed_at != manifest.signed_at
        {
            return Err(Error::InvalidAction(
                "the two envelopes of a signature must be made with the same key at the same time"
                    .to_string(),
            ));
        }
        Ok(Signature { header, manifest })
    }

    /// The envelope over the header.
    pub fn header(&self) -> &Envelope {
        &self.header
    }

    /// The envelope over the manifest.
    pub fn manifest(&self) -> &Envelope {
        &self.manifest
    }

    /// The key that made both envelopes.
    pub fn key_id(&self) -> KeyId {
        self.manifest.key_id
    }

    /// The signature as JSON, in the form it has among a manifest's actions.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        Action::Signature(self.clone()).write(&mut out);
        out
    }

    /// Read a signature from JSON, as it is among a manifest's actions.
    pub fn from_json(text: &[u8]) -> Result<Signature> {
        match Action::from_value(json::parse(text)?)? {
            Action::Signature(signature) => Ok(signature),
            other => Err(Error::InvalidAction(format!(
                "expected a Signature action, found a {} action",
                other.type_name()
            ))),
        }
    }
}

/// One thing a package contains.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Dir(Dir),
    File(File),
    SymLink(SymLink),
    Template(Template),
    Signature(Signature),
}

impl Action {
    /// The type as it is written: `Dir`, `File`, `SymLink`, `Template` or
    /// `Signature`.
    pub fn type_name(&self) -> &'static str {
        match self {
            Action::Dir(_) => "Dir",
            Action::File(_) => "File",
            Action::SymLink(_) => "SymLink",
            Action::Template(_) => "Template",
            Action::Signature(_) => "Signature",
        }
    }

    /// The path of a directory, file or symlink, and the path a template is
    /// written to. A signature has none.
    pub fn path(&self) -> Option<&TreePath> {
        match self {
            Action::Dir(dir) => Some(&dir.path),
            Action::File(file) => Some(&file.path),
            Action::SymLink(link) => Some(&link.path),
            Action::Template(template) => Some(&template.path),
            Action::Signature(_) => None,
        }
    }

    pub(crate) fn from_value(value: Value) -> Result<Action> {
        let mut fields = Fields::new(value, "an action")?;
        let kind = fields.string("type")?;
        let action = match kind.as_str() {
            "Dir" => Action::Dir(Dir {
                path: fields.string("path")?.parse()?,
                owner: fields.string("owner")?.parse()?,
                group: fields.string("group")?.parse()?,
                mode: fields.string("mode")?.parse()?,
            }),
            "File" => Action::File(File {
                path: fields.string("path")?.parse()?,
                owner: fields.string("owner")?.parse()?,
                group: fields.string("group")?.parse()?,
                mode: fields.string("mode")?.parse()?,
                digest: fields.string("digest")?.parse()?,
                offset: fields.u64("offset")?,
                csize: fields.u64("csize")?,
                size: fields.u64("size")?,
            }),
            "SymLink" => Action::SymLink(SymLink {
                path: fields.string("path")?.parse()?,
                owner: fields.string("owner")?.parse()?,
                group: fields.string("group")?.parse()?,
                target: fields.string("target")?.parse()?,
            }),
            "Template" => {
                let template = Template {
                    path: fields.string("path")?.parse()?,
                    owner: fields.string("owner")?.parse()?,
                    group: fields.string("group")?.parse()?,
                    mode: fields.string("mode")?.parse()?,
                    name: fields.string("name")?,
                    source: fields.string("source")?.parse()?,
                };
                Template::check_name(&template.name)?;
                Action::Template(template)
            }
            "Signature" => {
                let version = fields.u64("v")?;
                let mut shared = [const { String::new() }; 3];
                for (value, name) in shared.iter_mut().zip(SHARED) {
                    *value = fields.string(name)?;
                }
                let header = fields.object("header")?;
                let manifest = fields.object("manifest")?;
                Action::Signature(Signature::new(
                    envelope(version, &shared, header, "the header part of a signature")?,
                    envelope(
                        version,
                        &shared,
                        manifest,
                        "the manifest part of a signature",
                    )?,
                )?)
            }
            other => {
                return Err(Error::InvalidAction(format!(
                    "unknown action type {other:?}: expected Dir, File, SymLink, Template or Signature"
                )));
            }
        };
        fields.finish()?;
        Ok(action)
    }

    pub(crate) fn write(&self, out: &mut String) {
        let mut object = ObjectWriter::new(out);
        object.string("type", self.type_name());
        match self {
            Action::Dir(dir) => {
                object.string("path", dir.path.as_str());
                object.string("owner", dir.owner.as_str());
                object.string("group", dir.group.as_str());
                object.string("mode", &dir.mode.to_string());
            }
            Action::File(file) => {
                object.string("path", file.path.as_str());
                object.string("owner", file.owner.as_str());
                object.string("group", file.group.as_str());
                object.string("mode", &file.mode.to_string());
                object.string("digest", &file.digest.to_string());
                object.number("offset", file.offset);
                object.number("csize", file.csize);
                object.number("size", file.size);
            }
            Action::SymLink(link) => {
                object.string("path", link.path.as_str());
                object.string("owner", link.owner.as_str());
                object.string("group", link.group.as_str());
                object.string("target", link.target.as_str());
            }
            Action::Template(template) => {
                object.string("path", template.path.as_str());
                object.string("owner", template.owner.as_str());
                object.string("group", template.group.as_str());
                object.string("mode", &template.mode.to_string());
                object.string("name", &template.name);
                object.string("source", template.source.as_str());
            }
            Action::Signature(signature) => {
                // both envelopes have the same key and time, so either gives the shared fields
                let (version, shared, manifest) = envelope_fields(&signature.manifest);
                let (_, _, header) = envelope_fields(&signature.header);
                object.number("v", version);
                for (name, value) in SHARED.iter().zip(&shared) {
                    object.string(name, value);
                }
                for (name, part) in [("header", header), ("manifest", manifest)] {
                    let mut inner = ObjectWriter::new(object.field(name));
                    for (name, value) in PART.iter().zip(&part) {
                        inner.string(name, value);
                    }
                    inner.end();
                }
            }
        }
        object.end();
    }
}

/// The fields of an envelope that a signature states once, for both of its
/// envelopes, in the order they are written after the version.
const SHARED: [&str; 3] = ["alg", "key_id", "signed_at"];
/// The fields of an envelope that each part of a signature has.
const PART: [&str; 2] = ["digest", "sig"];

/// Put an envelope together from the fields a signature shares and one of its
/// parts. The shape is checked here, and what the fields mean by opki.
fn envelope(
    version: u64,
    shared: &[String; 3],
    part: Vec<(String, Value)>,
    what: &'static str,
) -> Result<Envelope> {
    let mut fields = Fields::new(Value::Object(part), what)?;
    let mut text = String::new();
    let mut object = ObjectWriter::new(&mut text);
    object.number("v", version);
    for (name, value) in SHARED.iter().zip(shared) {
        object.string(name, value);
    }
    for name in PART {
        object.string(name, &fields.string(name)?);
    }
    object.end();
    fields.finish()?;
    Ok(Envelope::from_json(&text)?)
}

/// An envelope's fields as opki writes them: the version, the shared fields
/// and the part.
fn envelope_fields(envelope: &Envelope) -> (u64, [String; 3], [String; 2]) {
    let value = json::parse(envelope.to_json().as_bytes()).expect("opki writes JSON");
    let mut fields = Fields::new(value, "an envelope").expect("opki writes an object");
    let mut field = |name| fields.string(name).expect("opki writes the field");
    let shared = SHARED.map(&mut field);
    let part = PART.map(&mut field);
    (
        fields.u64("v").expect("opki writes a version"),
        shared,
        part,
    )
}

impl AsRef<str> for TreePath {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for TreePath {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Target {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for Target {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Owner {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for Owner {
    fn borrow(&self) -> &str {
        &self.0
    }
}
