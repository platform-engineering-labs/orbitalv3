//! Where a package runs.

use crate::{Error, Result};
use std::{fmt, str::FromStr};

/// An operating system, or `all` for a package that runs on any.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Os {
    Linux,
    Darwin,
    All,
}

impl Os {
    pub fn as_str(self) -> &'static str {
        match self {
            Os::Linux => "linux",
            Os::Darwin => "darwin",
            Os::All => "all",
        }
    }
}

impl FromStr for Os {
    type Err = Error;

    fn from_str(text: &str) -> Result<Os> {
        match text {
            "linux" => Ok(Os::Linux),
            "darwin" => Ok(Os::Darwin),
            "all" => Ok(Os::All),
            _ => Err(Error::InvalidPlatform(
                text.to_string(),
                "the operating system must be linux, darwin or all",
            )),
        }
    }
}

impl fmt::Display for Os {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A processor architecture, or `all` for a package that runs on any.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Arch {
    X8664,
    Arm64,
    All,
}

impl Arch {
    pub fn as_str(self) -> &'static str {
        match self {
            Arch::X8664 => "x8664",
            Arch::Arm64 => "arm64",
            Arch::All => "all",
        }
    }
}

impl FromStr for Arch {
    type Err = Error;

    fn from_str(text: &str) -> Result<Arch> {
        match text {
            "x8664" => Ok(Arch::X8664),
            "arm64" => Ok(Arch::Arm64),
            "all" => Ok(Arch::All),
            _ => Err(Error::InvalidPlatform(
                text.to_string(),
                "the architecture must be x8664, arm64 or all",
            )),
        }
    }
}

impl fmt::Display for Arch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An operating system and an architecture: `linux-x8664`, `all-all`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Platform {
    pub os: Os,
    pub arch: Arch,
}

impl Platform {
    pub fn new(os: Os, arch: Arch) -> Platform {
        Platform { os, arch }
    }

    /// The platform this program was built for, or `None` if it is not one
    /// Orbital has packages for.
    pub fn current() -> Option<Platform> {
        let os = match std::env::consts::OS {
            "linux" => Os::Linux,
            "macos" => Os::Darwin,
            _ => return None,
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => Arch::X8664,
            "aarch64" => Arch::Arm64,
            _ => return None,
        };
        Some(Platform { os, arch })
    }

    /// Whether this is a machine's platform: neither part is `all`.
    pub fn is_host(self) -> bool {
        self.os != Os::All && self.arch != Arch::All
    }

    /// Whether a package for this platform runs on `host`.
    pub fn runs_on(self, host: Platform) -> bool {
        (self.os == Os::All || self.os == host.os)
            && (self.arch == Arch::All || self.arch == host.arch)
    }

    /// The platforms whose packages run on this host, most specific first:
    /// `os-arch`, `os-all`, `all-arch`, `all-all`.
    pub fn accepts(self) -> [Platform; 4] {
        [
            self,
            Platform::new(self.os, Arch::All),
            Platform::new(Os::All, self.arch),
            Platform::new(Os::All, Arch::All),
        ]
    }
}

impl FromStr for Platform {
    type Err = Error;

    fn from_str(text: &str) -> Result<Platform> {
        let Some((os, arch)) = text.split_once('-') else {
            return Err(Error::InvalidPlatform(
                text.to_string(),
                "must be os-arch, like linux-x8664",
            ));
        };
        Ok(Platform {
            os: os.parse()?,
            arch: arch.parse()?,
        })
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.os, self.arch)
    }
}
