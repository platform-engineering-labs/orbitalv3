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
    /// A file is not an archive, or breaks the format's rules.
    #[error("invalid archive: {0}")]
    InvalidArchive(String),
    /// An archive is compressed in a way this implementation does not know.
    #[error("unsupported compression {0}: this implementation reads compression 1, Zstandard")]
    UnsupportedCompression(u8),
    /// The payload does not hold what the manifest says a file is.
    #[error("the contents of {0} {1}")]
    ContentsMismatch(String, &'static str),
    /// What a package is to be built from, or extracted to, cannot be used.
    #[error("invalid source: {0}")]
    InvalidSource(String),
    /// An Opkgfile evaluated, and what it says breaks a rule.
    #[error("invalid Opkgfile: {0}")]
    InvalidOpkgfile(String),
    /// An Opkgfile could not be evaluated.
    #[error("the Opkgfile cannot be evaluated: {0}")]
    Pkl(String),
    /// A package has no file at a path.
    #[error("{0} is not a file of the package")]
    NoSuchFile(String),
    /// Reading or writing failed. Where a file or a directory is at fault,
    /// the message names it.
    #[error(transparent)]
    Io(#[from] std::io::Error),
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
            Error::InvalidArchive(_) => "invalid-archive",
            Error::UnsupportedCompression(_) => "unsupported-compression",
            Error::ContentsMismatch(..) => "contents-mismatch",
            Error::NoSuchFile(_) => "no-such-file",
            Error::InvalidSource(_) => "invalid-source",
            Error::InvalidOpkgfile(_) => "invalid-opkgfile",
            Error::Pkl(_) => "pkl",
            Error::Io(_) => "io",
            Error::Opki(err) => err.code(),
        }
    }
}

/// The error of a read or a write of `path` that failed: `error`, saying
/// which path it was.
#[cfg(feature = "archive")]
pub(crate) fn io_at(path: &std::path::Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |error| {
        Error::Io(std::io::Error::new(
            error.kind(),
            format!("{}: {error}", path.display()),
        ))
    }
}
