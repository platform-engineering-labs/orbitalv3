//! A package without its contents.

use crate::{
    Arch, Error, FORMAT_VERSION, Id, Method, Name, Os, PackageName, Platform, Requirement, Result,
    Signature, Version, has_control,
    json::{self, Fields, ObjectWriter, Value, write_array},
};
use opki::{Digest, Domain, DomainTrust, Verified, VerifyPolicy};
use std::collections::BTreeMap;

/// The longest an originator, a license or a summary may be, in characters.
const MAX_LINE: usize = 255;
/// The longest a description may be, in characters.
const MAX_DESCRIPTION: usize = 65_535;
/// The most requirements a header may have.
const MAX_REQUIREMENTS: usize = 256;
/// The most namespaces metadata may have, and the most keys a namespace may.
const MAX_METADATA: usize = 64;
/// The longest a metadata value may be, in characters.
const MAX_VALUE: usize = 1024;

/// Namespaces of keys and values that a package carries and Orbital does not
/// interpret.
pub type Metadata = BTreeMap<String, BTreeMap<String, String>>;

/// What a package is, without what it contains.
///
/// The fields are open, so a header can be built up piece by piece.
/// [`Header::validate`] says whether it is one that can be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub name: Name,
    /// A version with a build time.
    pub version: Version,
    pub publisher: Domain,
    /// Who wrote the software, if not the publisher.
    pub originator: Option<String>,
    pub license: Option<String>,
    pub arch: Arch,
    pub os: Os,
    /// One line.
    pub summary: String,
    pub description: String,
    pub requirements: Vec<Requirement>,
    pub metadata: Metadata,
}

impl Header {
    /// The package's full name.
    pub fn package_name(&self) -> PackageName {
        PackageName::new(self.publisher.clone(), self.name.clone())
    }

    /// The id of this build.
    ///
    /// # Errors
    ///
    /// If the version has no build time.
    pub fn id(&self) -> Result<Id> {
        Id::new(self.package_name(), self.version.clone())
    }

    /// The platform the package is for.
    pub fn platform(&self) -> Platform {
        Platform::unchecked(self.os, self.arch)
    }

    /// Check every rule a header has to keep.
    pub fn validate(&self) -> Result<()> {
        let bad = |why: String| Err(Error::InvalidHeader(why));
        // the operating system and the architecture are each one, and the
        // two together must be a platform
        Platform::new(self.os, self.arch)?;
        if self.version.build_time.is_none() {
            return bad(format!("the version {} has no build time", self.version));
        }
        for (field, value) in [("originator", &self.originator), ("license", &self.license)] {
            if let Some(value) = value {
                if !(1..=MAX_LINE).contains(&value.chars().count()) {
                    return bad(format!("{field} must be 1 to 255 characters"));
                }
                if has_control(value) {
                    return bad(format!("{field} must not contain a control character"));
                }
            }
        }
        if self.summary.chars().count() > MAX_LINE {
            return bad("the summary must not be longer than 255 characters".to_string());
        }
        if has_control(&self.summary) {
            return bad("the summary must not contain a control character".to_string());
        }
        if self.description.chars().count() > MAX_DESCRIPTION {
            return bad("the description must not be longer than 65535 characters".to_string());
        }
        // a description has lines, so it may have newlines and tabs, and nothing else
        if self
            .description
            .chars()
            .any(|ch| ch.is_control() && ch != '\n' && ch != '\t')
        {
            return bad(
                "the description must not contain control characters other than newline and tab"
                    .to_string(),
            );
        }

        if self.requirements.len() > MAX_REQUIREMENTS {
            return bad("a package cannot have more than 256 requirements".to_string());
        }
        if self.metadata.len() > MAX_METADATA {
            return bad("the metadata cannot have more than 64 namespaces".to_string());
        }
        let label =
            |text: &str| (1..=MAX_LINE).contains(&text.chars().count()) && !has_control(text);
        for (namespace, values) in &self.metadata {
            if !label(namespace) {
                return bad(
                    "a metadata namespace must be 1 to 255 characters with no control characters"
                        .to_string(),
                );
            }
            if values.len() > MAX_METADATA {
                return bad(format!(
                    "the metadata namespace {namespace:?} cannot have more than 64 keys"
                ));
            }
            for (key, value) in values {
                if !label(key) {
                    return bad(format!(
                        "a metadata key in {namespace:?} must be 1 to 255 characters with no control characters"
                    ));
                }
                if value.chars().count() > MAX_VALUE || has_control(value) {
                    return bad(format!(
                        "the metadata value {namespace:?}.{key:?} must be at most 1024 characters with no control characters"
                    ));
                }
            }
        }

        let own = self.package_name();
        for requirement in &self.requirements {
            requirement.validate()?;
            if requirement.method == Method::Provides
                && requirement.name.publisher != self.publisher
            {
                return bad(format!(
                    "{own} cannot provide {}, which belongs to another publisher",
                    requirement.name
                ));
            }
            if requirement.name == own && requirement.method != Method::Provides {
                return bad(format!(
                    "{own} {} itself",
                    match requirement.method {
                        Method::Conflicts => "conflicts with",
                        _ => "depends on",
                    }
                ));
            }
        }
        let sorted = self.sorted_requirements();
        if let Some(pair) = sorted.windows(2).find(|pair| pair[0] == pair[1]) {
            return bad(format!(
                "the requirement on {} is listed more than once",
                pair[0].name
            ));
        }
        Ok(())
    }

    /// The header as JSON, in the one form it is signed in.
    ///
    /// # Errors
    ///
    /// If the header is not valid.
    pub fn to_json(&self) -> Result<String> {
        self.validate()?;
        let mut out = String::new();
        let mut object = ObjectWriter::new(&mut out);
        self.write_fields(&mut object);
        object.end();
        Ok(out)
    }

    /// Read a header from JSON.
    pub fn from_json(text: &[u8]) -> Result<Header> {
        let mut fields = Fields::new(json::parse(text)?, "a header")?;
        let header = Header::from_fields(&mut fields)?;
        fields.finish()?;
        Ok(header)
    }

    /// The digest a header's signature is made over.
    ///
    /// # Errors
    ///
    /// If the header is not valid.
    pub fn digest(&self) -> Result<Digest> {
        Ok(Digest::of(self.to_json()?.as_bytes()))
    }

    /// Verify the header on its own against the signatures that came with it.
    ///
    /// The signatures are the `Signature` actions of the package the header
    /// belongs to. Only their header envelopes are looked at, so this needs
    /// nothing else of the package. `trust` is the snapshot for the header's
    /// publisher.
    ///
    /// # Errors
    ///
    /// [`Error::NoSignature`] without signatures; [`Error::NoValidSignature`]
    /// when none verifies.
    pub fn verify(
        &self,
        signatures: &[Signature],
        trust: &DomainTrust,
        policy: &VerifyPolicy,
    ) -> Result<Verified> {
        let digest = self.digest()?;
        if signatures.is_empty() {
            return Err(Error::NoSignature);
        }
        let mut failures = Vec::new();
        for signature in signatures {
            match opki::verify_digest(digest, signature.header(), &self.publisher, trust, policy) {
                Ok(verified) => return Ok(verified),
                Err(err) => failures.push(err),
            }
        }
        Err(Error::NoValidSignature(failures))
    }

    fn sorted_requirements(&self) -> Vec<&Requirement> {
        let mut sorted: Vec<&Requirement> = self.requirements.iter().collect();
        sorted.sort();
        sorted
    }

    /// Read the header's fields out of an object that may hold more.
    pub(crate) fn from_fields(fields: &mut Fields) -> Result<Header> {
        // the version decides how everything else is read, so it is looked at first
        match fields.u64("v")? {
            FORMAT_VERSION => {}
            other => return Err(Error::UnsupportedVersion(other)),
        }
        let name = fields.string("name")?.parse()?;
        let version = fields.string("version")?.parse()?;
        let publisher = fields.string("publisher")?.parse()?;
        let originator = fields.optional_string("originator")?;
        let license = fields.optional_string("license")?;
        let arch = fields.string("arch")?.parse()?;
        let os = fields.string("os")?.parse()?;
        let summary = fields.string("summary")?;
        let description = fields.string("description")?;
        let requirements = fields
            .array("requirements")?
            .into_iter()
            .map(Requirement::from_value)
            .collect::<Result<Vec<_>>>()?;

        let mut metadata = Metadata::new();
        for (namespace, value) in fields.object("metadata")? {
            let Value::Object(entries) = value else {
                return Err(Error::InvalidJson(format!(
                    "the metadata namespace {namespace:?} must be an object"
                )));
            };
            let mut values = BTreeMap::new();
            for (key, value) in entries {
                let Value::String(value) = value else {
                    return Err(Error::InvalidJson(format!(
                        "the metadata value {namespace:?}.{key:?} must be a string"
                    )));
                };
                values.insert(key, value);
            }
            metadata.insert(namespace, values);
        }

        let mut header = Header {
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
        header.requirements.sort();
        Ok(header)
    }

    /// Write the header's fields into an object that may get more. The header
    /// has been validated.
    pub(crate) fn write_fields(&self, object: &mut ObjectWriter) {
        object.number("v", FORMAT_VERSION);
        object.string("name", self.name.as_str());
        object.string("version", &self.version.to_string());
        object.string("publisher", self.publisher.as_str());
        if let Some(originator) = &self.originator {
            object.string("originator", originator);
        }
        if let Some(license) = &self.license {
            object.string("license", license);
        }
        object.string("arch", self.arch.as_str());
        object.string("os", self.os.as_str());
        object.string("summary", &self.summary);
        object.string("description", &self.description);
        write_array(
            object.field("requirements"),
            self.sorted_requirements(),
            |out, requirement| requirement.write(out),
        );
        // a BTreeMap of strings iterates in order of the keys' bytes
        let mut namespaces = ObjectWriter::new(object.field("metadata"));
        for (namespace, values) in &self.metadata {
            let mut entries = ObjectWriter::new(namespaces.field(namespace));
            for (key, value) in values {
                entries.string(key, value);
            }
            entries.end();
        }
        namespaces.end();
    }
}
