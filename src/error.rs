use pelz::Code;

/// Everything this crate reports.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A package name, short name, reference or id is not one.
    #[error("invalid name {0:?}: {1}")]
    InvalidName(String, &'static str),
    /// A version is not one.
    #[error("invalid version {0:?}: {1}")]
    InvalidVersion(String, &'static str),
    /// An operating system, architecture or platform is not one.
    #[error("invalid platform {0:?}: {1}")]
    InvalidPlatform(String, &'static str),
    /// A requirement or request breaks its rules.
    #[error("invalid requirement: {0}")]
    InvalidRequirement(String),
    /// A path or symlink target breaks its rules.
    #[error("invalid path {0:?}: {1}")]
    InvalidPath(String, &'static str),
    /// A mode is not four octal digits.
    #[error("invalid mode {0:?}: must be four octal digits, like 0755")]
    InvalidMode(String),
    /// An owner or group breaks its rules.
    #[error("invalid owner or group {0:?}: {1}")]
    InvalidOwner(String, &'static str),
    /// A header field breaks its rules.
    #[error("invalid header: {0}")]
    InvalidHeader(String),
    /// An action breaks its rules, or its type is not known.
    #[error("invalid action: {0}")]
    InvalidAction(String),
    /// The actions together break the manifest's rules.
    #[error("invalid manifest: {0}")]
    InvalidManifest(String),
    /// The text is not JSON of the expected shape.
    #[error("invalid JSON: {0}")]
    InvalidJson(String),
    /// A header or manifest is of a format version this implementation does
    /// not know.
    #[error("unsupported format version {0}: this implementation reads version 1")]
    UnsupportedVersion(u64),
    /// There is no signature to verify.
    #[error("there is no signature")]
    NoSignature,
    /// No signature verified. Holds why each one failed, in order.
    #[error("no signature is valid: {}", .0.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "))]
    NoValidSignature(Vec<opki::Error>),
    /// A publisher, digest or envelope is not what opki accepts, or signing failed.
    #[error(transparent)]
    Opki(#[from] opki::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Code for Error {
    fn code(&self) -> &'static str {
        match self {
            Error::InvalidName(..) => "invalid-name",
            Error::InvalidVersion(..) => "invalid-version",
            Error::InvalidPlatform(..) => "invalid-platform",
            Error::InvalidRequirement(_) => "invalid-requirement",
            Error::InvalidPath(..) => "invalid-path",
            Error::InvalidMode(_) => "invalid-mode",
            Error::InvalidOwner(..) => "invalid-owner",
            Error::InvalidHeader(_) => "invalid-header",
            Error::InvalidAction(_) => "invalid-action",
            Error::InvalidManifest(_) => "invalid-manifest",
            Error::InvalidJson(_) => "invalid-json",
            Error::UnsupportedVersion(_) => "unsupported-version",
            Error::NoSignature => "no-signature",
            Error::NoValidSignature(_) => "no-valid-signature",
            Error::Opki(err) => err.code(),
        }
    }
}
