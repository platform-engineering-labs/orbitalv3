//! A tree's configuration: what the tree is.
//!
//! It says what the tree is and nothing about what is in it: the platform its
//! packages are for, how they are verified, and how many transactions can be
//! reversed. It is kept in the tree's database, in the namespace `tree` of
//! `config`, each as a name, a type and a value.

use super::state::Setting;
use crate::{Error, Platform, Result};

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

/// What a tree is: what the namespace `tree` of its `config` says.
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
    Error::InvalidTree(format!("the tree's configuration: {why}"))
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

    /// The configuration as the tree's database has it: `os`, `arch`,
    /// `security` and `reversible`, in that order.
    pub fn settings(&self) -> Vec<Setting> {
        let one = |name: &str, kind: &str, value: String| Setting {
            name: name.to_string(),
            kind: kind.to_string(),
            value,
        };
        vec![
            one("os", "String", self.platform.os().to_string()),
            one("arch", "String", self.platform.arch().to_string()),
            one("security", "String", self.security.as_str().to_string()),
            one("reversible", "Int", self.reversible.to_string()),
        ]
    }

    /// The configuration that `settings` say, which are the namespace
    /// `tree` of a tree's `config`. What they do not say is as a new tree
    /// has it, and the platform is then `machine`'s.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidTree`] for a name that is none of the four, for a
    /// value that is not what its name takes, and where the platform is not
    /// said and there is no `machine`; [`Error::InvalidPlatform`] for a
    /// platform that is not a machine's.
    pub fn from_settings(settings: &[Setting], machine: Option<Platform>) -> Result<TreeConfig> {
        let (mut os, mut arch) = (None, None);
        let (mut security, mut reversible) = (Security::Default, 5);
        for setting in settings {
            match setting.name.as_str() {
                "os" => os = Some(setting.value.parse()?),
                "arch" => arch = Some(setting.value.parse()?),
                "security" => security = TreeConfig::security_of(&setting.value)?,
                "reversible" => reversible = TreeConfig::reversible_of(&setting.value)?,
                other => return Err(invalid(format!("unknown setting `{other}`"))),
            }
        }
        let platform = match (os, arch, machine) {
            (Some(os), Some(arch), _) => Platform::new(os, arch)?,
            (None, None, Some(machine)) => machine,
            (None, None, None) => {
                return Err(invalid(
                    "the platform is not set, and this machine's is not one a tree may be for",
                ));
            }
            _ => return Err(invalid("`os` and `arch` are set together")),
        };
        Ok(TreeConfig {
            security,
            reversible,
            ..TreeConfig::new(platform)?
        })
    }

    /// How a tree verifies, as its name: `default` or `offline`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidTree`] for any other.
    pub fn security_of(text: &str) -> Result<Security> {
        match text {
            "default" => Ok(Security::Default),
            "offline" => Ok(Security::Offline),
            other => Err(invalid(format!(
                "`security` must be `default` or `offline`, found {other:?}"
            ))),
        }
    }

    /// How many transactions can be reversed, as digits: 0 to 65535.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidTree`] for anything else.
    pub fn reversible_of(text: &str) -> Result<u16> {
        match text.bytes().all(|b| b.is_ascii_digit()) {
            true => text.parse().ok(),
            false => None,
        }
        .ok_or_else(|| invalid("`reversible` must be an integer from 0 to 65535"))
    }
}
