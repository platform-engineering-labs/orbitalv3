use crate::{Id, PackageName, Requirement};
use pelz::Code;

/// Everything this crate reports.
///
/// What is written of an error is what went wrong. What to do about it,
/// where the kind of error has something, is apart: [`Error::hint`].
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
    #[error("the archive is not signed")]
    NoSignature,
    /// No signature verified. Holds why each one failed, in order.
    #[error("no valid signature found: {}", .0.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "))]
    NoValidSignature(Vec<opki::Error>),
    /// A file is not an archive, or breaks the format's rules.
    #[error("invalid archive: {0}")]
    InvalidArchive(String),
    /// An archive is compressed in a way this implementation does not know.
    #[error("unsupported compression {0}: this implementation reads compression 1, Zstandard")]
    UnsupportedCompression(u8),
    /// The payload does not hold what the manifest says a file is.
    #[error("contents mismatch for {0}: {1}")]
    ContentsMismatch(String, &'static str),
    /// What a package is to be built from, or extracted to, cannot be used.
    #[error("invalid source: {0}")]
    InvalidSource(String),
    /// An Opkgfile evaluated, and what it says breaks a rule.
    #[error("invalid Opkgfile: {0}")]
    InvalidOpkgfile(String),
    /// A Treefile evaluated, and what it says breaks a rule.
    #[error("invalid Treefile: {0}")]
    InvalidTreefile(String),
    /// A template is not written as one is: a tag that is not closed.
    #[error("invalid template: {0}")]
    InvalidTemplate(String),
    /// A file that is written in Pkl could not be evaluated: an Opkgfile, a
    /// Treefile or a tree's configuration. It says which.
    #[error("{0}")]
    Pkl(String),
    /// A package has no file at a path.
    #[error("the package has no file {0}")]
    NoSuchFile(String),
    /// Reading or writing failed. Where a file or a directory is at fault,
    /// the message names it.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// A package that is to be removed or updated is not installed.
    #[error("{0} is not installed")]
    NotInstalled(String),
    /// A package that is to be removed is frozen.
    #[error("{0} is frozen")]
    Frozen(String),
    /// What is asked for cannot be had: no set of packages meets it. Holds
    /// why, as the reasons that cannot all hold, and whether leaving any one
    /// of them out would let the rest be met. That is only unknown when the
    /// search that would show it was stopped at its limit.
    #[error("{}", unsolvable(.reasons, *.minimal))]
    Unsolvable { reasons: Vec<Reason>, minimal: bool },
    /// The search for a set of packages was stopped at its limit.
    #[error(
        "dependency resolution gave up after {0} decisions: the request is too complex to solve"
    )]
    TooHard(u64),
    /// A channel's name breaks a rule, or no channel is named where one is
    /// needed.
    #[error("invalid channel: {0}")]
    InvalidChannel(String),
    /// A file is not a repository's metadata, or a row of it breaks a rule.
    #[error("invalid metadata: {0}")]
    InvalidMetadata(String),
    /// A package is another publisher's, or for another platform, than the
    /// repository's metadata it is put in.
    #[error("{0}")]
    NotOfRepository(String),
    /// A repository's metadata does not have a package that is named.
    #[error("package {0} not found")]
    NoSuchPackage(String),
    /// There is no repository where one is looked for.
    #[error("repository {0} not found")]
    NoSuchRepository(String),
    /// A package is published under the name and version of another that is
    /// not the same.
    #[error("{0} is already published with different contents")]
    Conflict(String),
    /// A package is published under the name and version of one that was
    /// yanked.
    #[error("{0} was yanked and cannot be published again")]
    Yanked(String),
    /// A repository was changed by others each time a change to it was
    /// tried.
    #[error("{0} was modified concurrently on every attempt")]
    Busy(String),
    /// A store refused what was asked of it: there is no credential, or not
    /// one that may.
    #[error("access denied: {0}")]
    AccessDenied(String),
    /// Where a repository is said to be is not somewhere one can be.
    #[error("invalid repository: {0}")]
    InvalidRepository(String),
    /// There is no tree to act on: none is current, and none was named.
    #[error("no tree: {0}")]
    NoTree(String),
    /// No Treefile was given, and the tree has no intent to apply again.
    #[error("no intent is recorded: {0}")]
    NoIntent(String),
    /// A Treefile a tree's intent is from cannot be evaluated again from
    /// what the tree has of it.
    #[error("the intent cannot be evaluated again: {0}")]
    NotReplayable(String),
    /// The registry has no tree of a name, or at a path.
    #[error("tree {0} is not registered")]
    NoSuchTree(String),
    /// A tree is registered under a name, or at a path, already.
    #[error("{0}")]
    TreeExists(String),
    /// A directory is not a tree, or a registry is not one.
    #[error("invalid tree: {0}")]
    InvalidTree(String),
    /// A key and its certificate cannot be kept: they do not go together,
    /// the certificate is not a signer's, or the store they are in is not a
    /// key store or can be read by others.
    #[error("invalid key: {0}")]
    InvalidKey(String),
    /// The store has a key for a publisher already.
    #[error("a key for {0} already exists")]
    KeyExists(String),
    /// The store has no key for a publisher.
    #[error("no key found for {0}")]
    NoSuchKey(String),
    /// A tree that root owns is to be changed by a user who is not root.
    #[error("{0} is owned by root: root privileges are required to change it")]
    Privileged(String),
    /// A tree is to be changed by a user who does not own it.
    #[error("{0}")]
    NotOwner(String),
    /// Text is not the id of a transaction.
    #[error("invalid transaction id {0:?}: {1}")]
    InvalidTransactionId(String, &'static str),
    /// A tree has a transaction that did not finish, and is not changed
    /// until it is finished or abandoned.
    #[error("transaction {0} is unfinished")]
    UnfinishedTransaction(String),
    /// A tree has no transaction of an id.
    #[error("transaction {0} not found")]
    NoSuchTransaction(String),
    /// Something is asked of a transaction that it cannot do as it stands.
    #[error("transaction {0}: {1}")]
    InvalidTransaction(String, String),
    /// A tree whose security is `offline` has no trust snapshot of a
    /// publisher.
    #[error("no cached trust data for {0}, and the tree's security is `offline`")]
    NoTrust(String),
    /// A publisher's trust could not be looked up.
    #[error("failed to look up trust data for {0}: {1}")]
    TrustLookup(String, String),
    /// A name without a publisher is the name of more than one package, and
    /// nothing chose among them.
    #[error("{0} is ambiguous, it matches {1}")]
    Ambiguous(String, String),
    /// What was asked for cannot be asked of what it was asked of.
    #[error("{0}: {1}")]
    InvalidRequest(String, &'static str),
    /// A transaction cannot be reversed as the tree stands.
    #[error("transaction {0} cannot be reversed: {1}")]
    NotReversible(String, String),
    /// Two packages would have one path in a tree.
    #[error("file conflict between packages: {0}")]
    Clash(String),
    /// A tree that was opened to read is to be changed.
    #[error("{0} was opened read-only and cannot be changed")]
    ReadOnly(String),
    /// A repository is in a tree's trust list already.
    #[error("{0}")]
    RepositoryExists(String),
    /// A package names a user or a group that the machine does not have.
    #[error("{0}")]
    NoSuchOwner(String),
    /// What is in a tree where a package's file is to go cannot be replaced.
    #[error("{0}")]
    InTheWay(String),
    /// A database could not be read or written.
    #[error("database error: {0}")]
    Database(String),
    /// A publisher, digest or envelope is not what opki accepts, or signing failed.
    #[error(transparent)]
    Opki(#[from] opki::Error),
    /// Reading, writing or opening a store failed.
    #[cfg(feature = "repository")]
    #[error(transparent)]
    Ostore(#[from] ostore::Error),
}

/// One of the things that cannot all hold when there is no solution: where a
/// clause of the search came from. It is written in one form, which is what
/// the test vectors hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// A job, by its place among the jobs, from 0, and what it asks, in
    /// words: `a.example/app is to be installed`.
    Job(usize, String),
    /// A frozen package stays as it is.
    Frozen(Id),
    /// An installed name stays, at some version, unless it is removed.
    Installed(PackageName),
    /// A package needs what a requirement asks for.
    Depends(Id, Requirement),
    /// A package cannot be in a tree with another.
    Conflicts(Id, Id),
    /// A tree has one version of a name. The older is first.
    OneVersion(Id, Id),
}

impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reason::Job(place, _) => write!(f, "job {place}"),
            Reason::Frozen(id) => write!(f, "frozen {id}"),
            Reason::Installed(name) => write!(f, "installed {name}"),
            Reason::Depends(id, requirement) => {
                write!(
                    f,
                    "depends {id} on {} {}",
                    requirement.name, requirement.operator
                )?;
                match &requirement.version {
                    Some(version) => write!(f, " {version}"),
                    None => Ok(()),
                }
            }
            Reason::Conflicts(id, other) => write!(f, "conflicts {id} with {other}"),
            Reason::OneVersion(older, newer) => write!(f, "one-version {older} {newer}"),
        }
    }
}

impl Reason {
    /// The reason in words, for a person: what [`Reason`] is written as is
    /// one form for programs and the test vectors, and names a job by its
    /// place, which says nothing to whoever asked.
    pub fn explain(&self) -> String {
        let wanted = |requirement: &Requirement| match &requirement.version {
            Some(version) => format!("{} {} {version}", requirement.name, requirement.operator),
            None => requirement.name.to_string(),
        };
        match self {
            Reason::Job(_, asked) => asked.clone(),
            Reason::Frozen(id) => format!("{id} is frozen and cannot change"),
            Reason::Installed(name) => {
                format!("{name} is installed and was not asked to be removed")
            }
            Reason::Depends(id, requirement) => format!("{id} requires {}", wanted(requirement)),
            Reason::Conflicts(id, other) => format!("{id} conflicts with {other}"),
            Reason::OneVersion(older, newer) => {
                format!(
                    "{older} and {newer} cannot both be installed: only one version of a package is allowed"
                )
            }
        }
    }
}

/// What is said where there is no solution: each reason in words. Where the
/// one reason is a job, there is nothing that does it.
fn unsolvable(reasons: &[Reason], minimal: bool) -> String {
    let more = match minimal {
        true => "",
        false => " (some of these reasons may not be needed)",
    };
    match reasons {
        [Reason::Job(_, asked)] => {
            format!(
                "cannot resolve dependencies{more}: {asked}, but no available package satisfies that"
            )
        }
        _ => format!(
            "cannot resolve dependencies{more}: {}",
            reasons
                .iter()
                .map(Reason::explain)
                .collect::<Vec<_>>()
                .join("; ")
        ),
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    /// What to do about the error, where there is something to do: said
    /// apart from what went wrong, so that a program can show it its own
    /// way, or not at all. It is a clause with no capital and no full stop,
    /// as a message is.
    ///
    /// It is of the kind of error and not of the one that was raised: each
    /// code that has a hint has one, the same wherever the error came from,
    /// and the same in orbital-go.
    pub fn hint(&self) -> Option<&'static str> {
        hint_of(self.code())
    }
}

/// The hint of each code that has one: see [`Error::hint`].
pub fn hint_of(code: &str) -> Option<&'static str> {
    Some(match code {
        "frozen" => "thaw it before changing it",
        "busy" => "try again",
        "unfinished-transaction" => "retry it to finish it, or abandon it to close it as it is",
        "no-trust" => "refresh once with security `default` to fetch it",
        "trust-lookup" => "to use the copy the tree has, set its security to `offline`",
        "ambiguous" => "specify it as publisher/name",
        "no-tree" => {
            "create a tree with `tree init`, register one with `tree add`, or choose one with `tree switch`"
        }
        _ => return None,
    })
}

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
            Error::NotInstalled(_) => "not-installed",
            Error::Frozen(_) => "frozen",
            Error::Unsolvable { .. } => "unsolvable",
            Error::TooHard(_) => "too-hard",
            Error::InvalidChannel(_) => "invalid-channel",
            Error::InvalidMetadata(_) => "invalid-metadata",
            Error::NotOfRepository(_) => "not-of-repository",
            Error::NoSuchPackage(_) => "no-such-package",
            Error::NoSuchRepository(_) => "no-such-repository",
            Error::Conflict(_) => "conflict",
            Error::Yanked(_) => "yanked",
            Error::Busy(_) => "busy",
            Error::AccessDenied(_) => "access-denied",
            Error::InvalidRepository(_) => "invalid-repository",
            Error::InvalidTransactionId(..) => "invalid-transaction-id",
            Error::Clash(_) => "clash",
            Error::ReadOnly(_) => "read-only",
            Error::RepositoryExists(_) => "repository-exists",
            Error::NoSuchOwner(_) => "no-such-owner",
            Error::InTheWay(_) => "in-the-way",
            Error::UnfinishedTransaction(_) => "unfinished-transaction",
            Error::NoSuchTransaction(_) => "no-such-transaction",
            Error::InvalidTransaction(..) => "invalid-transaction",
            Error::NotReversible(..) => "not-reversible",
            Error::Ambiguous(..) => "ambiguous",
            Error::InvalidRequest(..) => "invalid-request",
            Error::NoTrust(_) => "no-trust",
            Error::TrustLookup(..) => "trust-lookup",
            Error::InvalidKey(_) => "invalid-key",
            Error::KeyExists(_) => "key-exists",
            Error::NoSuchKey(_) => "no-such-key",
            Error::Privileged(_) => "privileged",
            Error::NotOwner(_) => "not-owner",
            Error::NoTree(_) => "no-tree",
            Error::NoIntent(_) => "no-intent",
            Error::NotReplayable(_) => "not-replayable",
            Error::NoSuchTree(_) => "no-such-tree",
            Error::TreeExists(_) => "tree-exists",
            Error::InvalidTree(_) => "invalid-tree",
            Error::InvalidTreefile(_) => "invalid-treefile",
            Error::InvalidTemplate(_) => "invalid-template",
            Error::Database(_) => "database",
            Error::Opki(err) => err.code(),
            #[cfg(feature = "repository")]
            Error::Ostore(err) => err.code(),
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

#[cfg(feature = "archive")]
/// Let everybody read the file at `path`, and only its owner write it: what
/// is kept in a tree is read by whoever uses the tree, and a file that is
/// staged is its owner's alone until this is said.
pub(crate) fn readable(path: &std::path::Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644))
            .map_err(io_at(path))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(feature = "archive")]
/// Make the directory `dir` and whatever is above it that is not there, and
/// let everybody read and enter what was made, whatever the mask of who runs
/// this is. What was there already is left as it was.
pub(crate) fn make_dirs(dir: &std::path::Path) -> Result<()> {
    let mut made = Vec::new();
    let mut above = Some(dir);
    while let Some(path) = above {
        if path.as_os_str().is_empty() || path.exists() {
            break;
        }
        made.push(path);
        above = path.parent();
    }
    std::fs::create_dir_all(dir).map_err(io_at(dir))?;
    #[cfg(unix)]
    for path in made {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(io_at(path))?;
    }
    #[cfg(not(unix))]
    let _ = made;
    Ok(())
}
