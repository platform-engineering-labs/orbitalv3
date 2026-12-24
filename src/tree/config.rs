//! A tree's configuration, `tree.pkl`.
//!
//! It says what the tree is and nothing about what is in it: the platform its
//! packages are for, how they are verified, and how many transactions can be
//! reversed. It is written in Pkl, amends `orbital:/tree.pkl`, which this
//! crate carries, and is evaluated in process.

use crate::{Error, Platform, Result, schema};
use serde_json::Value;
use std::path::Path;

/// How what is installed is verified.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Security {
    /// Against the publisher's keys, which are looked up again when what the
    /// tree has of them has run out.
    #[default]
    Default,
    /// Against what the tree has of them, with nothing looked up.
    Offline,
}

impl Security {
    pub fn as_str(self) -> &'static str {
        match self {
            Security::Default => "default",
            Security::Offline => "offline",
        }
    }
}

impl std::fmt::Display for Security {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a tree's `tree.pkl` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeConfig {
    /// The platform the tree's packages are for: a machine's, with an
    /// operating system and an architecture of its own. It is the tree's,
    /// and need not be that of the machine the tree is on.
    pub platform: Platform,
    pub security: Security,
    /// How many of the last transactions can be reversed without fetching:
    /// cleaning the cache keeps the archives of what they removed.
    pub reversible: u16,
}

fn invalid(why: impl std::fmt::Display) -> Error {
    Error::InvalidTree(format!("tree.pkl: {why}"))
}

impl TreeConfig {
    /// The configuration of a new tree for `platform`, with the rest as the
    /// schema has it.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidPlatform`] if `platform` is not a machine's.
    pub fn new(platform: Platform) -> Result<TreeConfig> {
        if !platform.is_host() {
            return Err(Error::InvalidPlatform(
                platform.to_string(),
                "a tree requires a specific operating system and architecture, not `all`",
            ));
        }
        Ok(TreeConfig {
            platform,
            security: Security::Default,
            reversible: 5,
        })
    }

    /// Whether this is what a tree may be configured with: one that was
    /// made by [`TreeConfig::new`] is, and one that was changed since may
    /// not be.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidPlatform`] for a platform that is not a machine's.
    pub fn validate(&self) -> Result<()> {
        TreeConfig::new(self.platform).map(|_| ())
    }

    /// The configuration as the text of a `tree.pkl`. What is as the schema
    /// has it is left out.
    pub fn to_pkl(&self) -> String {
        let mut text = format!(
            "amends \"orbital:/tree.pkl\"\n\nos = \"{}\"\narch = \"{}\"\n",
            self.platform.os(),
            self.platform.arch()
        );
        if self.security != Security::Default {
            text.push_str(&format!("security = \"{}\"\n", self.security.as_str()));
        }
        if self.reversible != 5 {
            text.push_str(&format!("reversible = {}\n", self.reversible));
        }
        text
    }

    /// Evaluate the `tree.pkl` at `path`.
    ///
    /// It may import the schema, Pkl's own modules and files. It reads
    /// nothing: not the environment, not a property and not a file.
    ///
    /// # Errors
    ///
    /// [`Error::Pkl`] when it cannot be evaluated, [`Error::InvalidTree`]
    /// when what it evaluates to is not a tree's configuration, and
    /// [`Error::InvalidPlatform`] for a platform that is not a machine's.
    pub fn load(path: &Path) -> Result<TreeConfig> {
        // with nothing allowed to be read
        let evaluated = schema::evaluate(
            path,
            schema::Options {
                what: "tree.pkl",
                ..schema::Options::default()
            },
        )?;
        let Value::Object(mut fields) = evaluated else {
            return Err(invalid("expected an object"));
        };
        let mut text = |name: &str| -> Result<String> {
            match fields.remove(name) {
                Some(Value::String(text)) => Ok(text),
                Some(_) => Err(invalid(format!("`{name}` must be a string"))),
                None => Err(invalid(format!("missing `{name}`"))),
            }
        };
        let os = text("os")?.parse()?;
        let arch = text("arch")?.parse()?;
        let security = match text("security")?.as_str() {
            "default" => Security::Default,
            "offline" => Security::Offline,
            other => {
                return Err(invalid(format!(
                    "`security` must be \"default\" or \"offline\", found {other:?}"
                )));
            }
        };
        let reversible = match fields.remove("reversible") {
            Some(Value::Number(count)) => count
                .as_u64()
                .and_then(|count| u16::try_from(count).ok())
                .ok_or_else(|| invalid("`reversible` must be an integer from 0 to 65535"))?,
            _ => return Err(invalid("`reversible` is missing or not a number")),
        };
        if let Some(name) = fields.keys().next() {
            return Err(invalid(format!("unknown field `{name}`")));
        }
        Ok(TreeConfig {
            security,
            reversible,
            ..TreeConfig::new(Platform::new(os, arch)?)?
        })
    }
}
