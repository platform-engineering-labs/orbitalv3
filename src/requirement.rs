//! What a package says about other packages, and what a person asks for.

use crate::{
    Error, PackageName, Reference, Result, Version,
    json::{self, Fields, ObjectWriter, Value},
};
use std::{cmp::Ordering, fmt, str::FromStr};

/// What a requirement says about the package it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Method {
    /// The named package must be installed.
    Depends,
    /// The named package must not be installed.
    Conflicts,
    /// This package stands in for the named one, which is another name of
    /// the same publisher.
    Provides,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Depends => "depends",
            Method::Conflicts => "conflicts",
            Method::Provides => "provides",
        }
    }
}

impl FromStr for Method {
    type Err = Error;

    fn from_str(text: &str) -> Result<Method> {
        match text {
            "depends" => Ok(Method::Depends),
            "conflicts" => Ok(Method::Conflicts),
            "provides" => Ok(Method::Provides),
            _ => Err(Error::InvalidRequirement(format!(
                "unknown method {text:?}: expected depends, conflicts or provides"
            ))),
        }
    }
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Which versions a requirement is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Operator {
    /// Any version.
    Any,
    /// The same release, or the same build if the requirement names one.
    Eq,
    /// The same build.
    Exq,
    /// That version or later.
    Gte,
    /// That version or earlier.
    Lte,
}

impl Operator {
    pub fn as_str(self) -> &'static str {
        match self {
            Operator::Any => "ANY",
            Operator::Eq => "EQ",
            Operator::Exq => "EXQ",
            Operator::Gte => "GTE",
            Operator::Lte => "LTE",
        }
    }
}

impl FromStr for Operator {
    type Err = Error;

    fn from_str(text: &str) -> Result<Operator> {
        match text {
            "ANY" => Ok(Operator::Any),
            "EQ" => Ok(Operator::Eq),
            "EXQ" => Ok(Operator::Exq),
            "GTE" => Ok(Operator::Gte),
            "LTE" => Ok(Operator::Lte),
            _ => Err(Error::InvalidRequirement(format!(
                "unknown operator {text:?}: expected ANY, EQ, EXQ, GTE or LTE"
            ))),
        }
    }
}

impl fmt::Display for Operator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a package says about another package.
///
/// The derived order is the order requirements are written in: by name, then
/// method, then operator, then version.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Requirement {
    pub(crate) name: PackageName,
    pub(crate) method: Method,
    pub(crate) operator: Operator,
    /// Absent for [`Operator::Any`], present for the others.
    pub(crate) version: Option<Version>,
}

impl Requirement {
    /// The package it is about.
    pub fn name(&self) -> &PackageName {
        &self.name
    }

    /// What it says of the package: that it is needed, stood in for, or
    /// not to be there.
    pub fn method(&self) -> Method {
        self.method
    }

    /// Which versions it is about, with [`Requirement::version`].
    pub fn operator(&self) -> Operator {
        self.operator
    }

    /// The version its operator is of: none for [`Operator::Any`], and one
    /// for the others.
    pub fn version(&self) -> Option<&Version> {
        self.version.as_ref()
    }

    /// A requirement about any version of a package.
    pub fn any(name: PackageName, method: Method) -> Requirement {
        Requirement {
            name,
            method,
            operator: Operator::Any,
            version: None,
        }
    }

    /// A requirement about some versions of a package.
    ///
    /// # Errors
    ///
    /// If the operator and version do not go together: see [`Requirement::validate`].
    pub fn new(
        name: PackageName,
        method: Method,
        operator: Operator,
        version: Version,
    ) -> Result<Requirement> {
        let requirement = Requirement {
            name,
            method,
            operator,
            version: Some(version),
        };
        requirement.validate()?;
        Ok(requirement)
    }

    /// Check that the method, the operator and the version go together:
    ///
    /// - `ANY` has no version, the others have one, and `EXQ` has one with a
    ///   build time.
    /// - `provides` takes `ANY`, or `EQ` with a version that has no build time.
    pub fn validate(&self) -> Result<()> {
        let bad = |why: &str| Err(Error::InvalidRequirement(format!("{}: {why}", self.name)));
        if self.method == Method::Provides {
            // a package stands in for a name, or for one release of it
            match (self.operator, &self.version) {
                (Operator::Any | Operator::Eq, _) => {}
                _ => return bad("provides requires the operator ANY, or EQ with a version"),
            }
            if self
                .version
                .as_ref()
                .is_some_and(|v| v.build_time.is_some())
            {
                return bad("provides requires a version without a build time");
            }
        }
        match (self.operator, &self.version) {
            (Operator::Any, Some(_)) => bad("the operator ANY does not take a version"),
            (Operator::Any, None) => Ok(()),
            (operator, None) => bad(&format!("the operator {operator} requires a version")),
            (Operator::Exq, Some(version)) if version.build_time.is_none() => {
                bad("the operator EXQ requires a version with a build time")
            }
            (_, Some(_)) => Ok(()),
        }
    }

    /// Whether a version meets this requirement's operator and version. The
    /// method and the name are the caller's to look at.
    ///
    /// A requirement version without a build time stands for every build of
    /// that release.
    pub fn is_met_by(&self, version: &Version) -> bool {
        let Some(required) = &self.version else {
            return self.operator == Operator::Any;
        };
        // how `version` stands to the requirement: by release alone when the
        // requirement names a release, by build when it names a build
        let order = match required.build_time {
            None => version.cmp_release(required),
            Some(_) => version.cmp(required),
        };
        match self.operator {
            Operator::Any => true,
            Operator::Exq => version.same_build(required),
            Operator::Eq => order == Ordering::Equal,
            Operator::Gte => order != Ordering::Less,
            Operator::Lte => order != Ordering::Greater,
        }
    }

    /// The requirement as JSON, as it is written in a header.
    ///
    /// # Errors
    ///
    /// If the operator and version do not go together.
    pub fn to_json(&self) -> Result<String> {
        self.validate()?;
        let mut out = String::new();
        self.write(&mut out);
        Ok(out)
    }

    /// Read a requirement from JSON.
    pub fn from_json(text: &[u8]) -> Result<Requirement> {
        Requirement::from_value(json::parse(text)?)
    }

    pub(crate) fn from_value(value: Value) -> Result<Requirement> {
        let mut fields = Fields::new(value, "a requirement")?;
        let requirement = Requirement {
            name: fields.string("name")?.parse()?,
            method: fields.string("method")?.parse()?,
            operator: fields.string("operator")?.parse()?,
            version: fields
                .optional_string("version")?
                .map(|text| text.parse())
                .transpose()?,
        };
        fields.finish()?;
        requirement.validate()?;
        Ok(requirement)
    }

    pub(crate) fn write(&self, out: &mut String) {
        let mut object = ObjectWriter::new(out);
        object.string("name", &self.name.to_string());
        object.string("method", self.method.as_str());
        object.string("operator", self.operator.as_str());
        if let Some(version) = &self.version {
            object.string("version", &version.to_string());
        }
        object.end();
    }
}

/// What a person asks for: a package, and optionally which version of it.
///
/// `formae`, `platform.engineering/formae@1.2.3`, or with a build time to name
/// one build.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Request {
    pub reference: Reference,
    pub version: Option<Version>,
}

impl Request {
    /// The operator the request means: any version, that release, or that build.
    pub fn operator(&self) -> Operator {
        match &self.version {
            None => Operator::Any,
            Some(version) if version.build_time.is_none() => Operator::Eq,
            Some(_) => Operator::Exq,
        }
    }

    /// The requirement this request is once the package's publisher is known.
    pub fn requirement(&self, name: PackageName) -> Requirement {
        Requirement {
            name,
            method: Method::Depends,
            operator: self.operator(),
            version: self.version.clone(),
        }
    }
}

impl FromStr for Request {
    type Err = Error;

    fn from_str(text: &str) -> Result<Request> {
        match text.split_once('@') {
            Some((reference, version)) => Ok(Request {
                reference: reference.parse()?,
                version: Some(version.parse()?),
            }),
            None => Ok(Request {
                reference: text.parse()?,
                version: None,
            }),
        }
    }
}

impl fmt::Display for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.reference)?;
        if let Some(version) = &self.version {
            write!(f, "@{version}")?;
        }
        Ok(())
    }
}
