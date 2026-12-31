//! Looking at what is in a tree against what the tree says is installed, and
//! putting right what differs.
//!
//! What the tree says is its database: each installed package's manifest,
//! with every directory, file and symlink the package has, a file's size and
//! the digest of its contents, and who each belongs to. To verify is to read
//! the tree and say where it is not that. To repair is to make it that
//! again: what is only a mode, an owner or where a symlink leads is put right
//! where it is, and a file whose contents are gone or changed is taken from
//! the package's archive again.

use super::Tree;
use super::files::{
    Contents, MachineOwners, Owners, UNLISTED_DIR, beside, ids, owner_of, placed, put, unlisted,
};
use super::rendered::RenderedFault;
use super::state::Kind;
use crate::{
    Action, Dir, Error, File, Manifest, PackageName, Result, SymLink, error::io_at, opki::Digest,
};
use std::{
    collections::BTreeMap,
    fmt, fs,
    io::{self, Write},
    os::unix::fs::{MetadataExt, PermissionsExt, lchown, symlink},
    path::Path,
};

/// How something in a tree differs from what its package has.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fault {
    /// Nothing is there.
    Missing,
    /// Something else is there: a directory where a file is to be, and so
    /// on. `found` is what is.
    WrongKind { found: &'static str },
    /// A file is not as long as the package's.
    Size { expected: u64, found: u64 },
    /// A file is as long as the package's, and its contents are not the
    /// package's.
    Contents,
    /// The permissions differ, as octal numbers are written.
    Mode { expected: u32, found: u32 },
    /// The user or the group differs, in a tree that root owns: `expected`
    /// is names, `user:group`, and `found` is numbers.
    Owner { expected: String, found: String },
    /// A symlink leads somewhere else.
    Target { expected: String, found: String },
    /// It could not be read, so what it is is not known.
    Unreadable(String),
}

impl Fault {
    /// A name for the kind of fault, which does not change.
    pub fn code(&self) -> &'static str {
        match self {
            Fault::Missing => "missing",
            Fault::WrongKind { .. } => "wrong-kind",
            Fault::Size { .. } => "size",
            Fault::Contents => "contents",
            Fault::Mode { .. } => "mode",
            Fault::Owner { .. } => "owner",
            Fault::Target { .. } => "target",
            Fault::Unreadable(_) => "unreadable",
        }
    }

    /// What the package has, where the fault is that something differs from
    /// it, as text.
    pub fn expected(&self) -> Option<String> {
        match self {
            Fault::Size { expected, .. } => Some(expected.to_string()),
            Fault::Mode { expected, .. } => Some(format!("{expected:04o}")),
            Fault::Owner { expected, .. } | Fault::Target { expected, .. } => {
                Some(expected.clone())
            }
            _ => None,
        }
    }

    /// What is there, where the fault is that something differs, as text.
    pub fn found(&self) -> Option<String> {
        match self {
            Fault::WrongKind { found } => Some((*found).to_string()),
            Fault::Size { found, .. } => Some(found.to_string()),
            Fault::Mode { found, .. } => Some(format!("{found:04o}")),
            Fault::Owner { found, .. } | Fault::Target { found, .. } => Some(found.clone()),
            Fault::Unreadable(why) => Some(why.clone()),
            _ => None,
        }
    }

    /// Whether putting it right takes the file's contents, from the
    /// package's archive.
    fn needs_contents(&self) -> bool {
        matches!(
            self,
            Fault::Missing
                | Fault::WrongKind { .. }
                | Fault::Size { .. }
                | Fault::Contents
                | Fault::Unreadable(_)
        )
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Missing => f.write_str("missing"),
            Fault::WrongKind { found } => write!(f, "is a {found}"),
            Fault::Size { expected, found } => {
                write!(f, "is {found} bytes, not {expected}")
            }
            Fault::Contents => f.write_str("contents changed"),
            Fault::Mode { expected, found } => {
                write!(f, "mode is {found:04o}, not {expected:04o}")
            }
            Fault::Owner { expected, found } => {
                write!(f, "owner is {found}, not {expected}")
            }
            Fault::Target { expected, found } => {
                write!(f, "leads to {found}, not {expected}")
            }
            Fault::Unreadable(why) => write!(f, "cannot be read: {why}"),
        }
    }
}

/// One thing in a tree that is not as its package has it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Issue {
    /// The package that has it.
    pub package: PackageName,
    /// Where it is, in the tree.
    pub path: String,
    /// What the package has there. `None` is a directory the package has
    /// something in and does not list.
    pub kind: Option<Kind>,
    pub fault: Fault,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} ({})", self.path, self.fault, self.package)
    }
}

/// An issue that was not put right, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unrepaired {
    pub issue: Issue,
    pub why: String,
}

/// What a repair did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Repaired {
    /// The issues that were put right.
    pub repaired: Vec<Issue>,
    /// Those that were not.
    pub unrepaired: Vec<Unrepaired>,
}

/// The contents of a package's files, or why there are none.
pub type Got = std::result::Result<Box<dyn Contents>, String>;

/// What every package says of each directory that any lists: a directory
/// that several packages list is as any one of them has it.
pub type Directories = BTreeMap<String, Vec<Dir>>;

/// The directories that `manifests` list.
pub fn directories<'a>(manifests: impl IntoIterator<Item = &'a Manifest>) -> Directories {
    let mut listed = Directories::new();
    for manifest in manifests {
        for action in placed(manifest) {
            if let Action::Dir(dir) = action {
                listed
                    .entry(dir.path.as_str().to_string())
                    .or_default()
                    .push(dir.clone());
            }
        }
    }
    listed
}

pub(super) fn what(found: &fs::Metadata) -> &'static str {
    let kind = found.file_type();
    if kind.is_dir() {
        "directory"
    } else if kind.is_file() {
        "file"
    } else if kind.is_symlink() {
        "symlink"
    } else {
        "special file"
    }
}

/// The permissions that are looked at: all of them in a tree that root
/// owns, and without set-user-id, set-group-id and sticky in any other,
/// where they are not applied.
fn mode_of(bits: u16, owners: Option<&dyn Owners>) -> u32 {
    match owners {
        Some(_) => u32::from(bits) & 0o7777,
        None => u32::from(bits) & 0o777,
    }
}

/// Whether what is at a place belongs to who the package says, where that is
/// looked at: the fault if it does not.
fn owner_fault(
    found: &fs::Metadata,
    action: &Action,
    owners: Option<&dyn Owners>,
) -> Option<Fault> {
    let (owners, (owner, group)) = (owners?, owner_of(action)?);
    let is = format!("{}:{}", found.uid(), found.gid());
    match ids(owners, owner, group) {
        Ok((user, group)) if (user, group) == (found.uid(), found.gid()) => None,
        _ => Some(Fault::Owner {
            expected: format!("{owner}:{group}"),
            found: is,
        }),
    }
}

/// Look at what the package of `manifest` has in the tree at `root`, and
/// give every way it is not as the package has it. Nothing is changed.
///
/// With `owners`, who each thing belongs to is looked at, and its
/// permissions whole: that is for a tree that root owns. `listed` is what
/// every installed package says of the directories any lists.
///
/// What cannot be read is an issue, and no error. The issues are in the
/// order of their paths.
pub fn verify_files(
    root: &Path,
    manifest: &Manifest,
    owners: Option<&dyn Owners>,
    listed: &Directories,
) -> Result<Vec<Issue>> {
    let package = manifest.header().package_name();
    let mut issues = Vec::new();
    let mut issue = |path: &str, kind: Option<Kind>, fault: Fault| {
        issues.push(Issue {
            package: package.clone(),
            path: path.to_string(),
            kind,
            fault,
        });
    };
    for above in unlisted(manifest) {
        // through a symlink: one that leads to a directory is one
        match fs::metadata(root.join(&above)) {
            Ok(found) if found.is_dir() => {}
            Ok(found) => issue(
                &above,
                None,
                Fault::WrongKind {
                    found: what(&found),
                },
            ),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                issue(&above, None, Fault::Missing);
            }
            Err(error) => issue(&above, None, Fault::Unreadable(error.to_string())),
        }
    }
    for action in placed(manifest) {
        let Some(path) = action.path() else { continue };
        let path = path.as_str();
        let place = root.join(path);
        let kind = match action {
            Action::Dir(_) => Kind::Dir,
            Action::File(_) => Kind::File,
            _ => Kind::SymLink,
        };
        let found = match fs::symlink_metadata(&place) {
            Ok(found) => found,
            // nothing is there, and nothing can be where something that is
            // no directory is above it
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                issue(path, Some(kind), Fault::Missing);
                continue;
            }
            Err(error) => {
                issue(path, Some(kind), Fault::Unreadable(error.to_string()));
                continue;
            }
        };
        let is = found.permissions().mode() & 0o7777;
        match action {
            Action::Dir(dir) => {
                if !found.is_dir() {
                    issue(
                        path,
                        Some(kind),
                        Fault::WrongKind {
                            found: what(&found),
                        },
                    );
                    continue;
                }
                // as any package that lists it has it
                let own = [dir.clone()];
                let any = listed.get(path).map_or(&own[..], Vec::as_slice);
                let masked = |bits: u32| match owners {
                    Some(_) => bits,
                    None => bits & 0o777,
                };
                if !any
                    .iter()
                    .any(|one| mode_of(one.mode.bits(), owners) == masked(is))
                {
                    issue(
                        path,
                        Some(kind),
                        Fault::Mode {
                            expected: mode_of(dir.mode.bits(), owners),
                            found: masked(is),
                        },
                    );
                }
                let faults: Vec<Option<Fault>> = any
                    .iter()
                    .map(|one| owner_fault(&found, &Action::Dir(one.clone()), owners))
                    .collect();
                if faults.iter().all(Option::is_some)
                    && let Some(fault) = owner_fault(&found, action, owners)
                {
                    issue(path, Some(kind), fault);
                }
            }
            Action::File(file) => {
                if !found.is_file() {
                    issue(
                        path,
                        Some(kind),
                        Fault::WrongKind {
                            found: what(&found),
                        },
                    );
                    continue;
                }
                if found.len() != file.size {
                    issue(
                        path,
                        Some(kind),
                        Fault::Size {
                            expected: file.size,
                            found: found.len(),
                        },
                    );
                } else {
                    let read = fs::File::open(&place)
                        .map_err(|error| error.to_string())
                        .and_then(|open| {
                            Digest::from_reader(io::BufReader::new(open))
                                .map_err(|error| error.to_string())
                        });
                    match read {
                        Ok(digest) if digest == file.digest => {}
                        Ok(_) => issue(path, Some(kind), Fault::Contents),
                        Err(why) => issue(path, Some(kind), Fault::Unreadable(why)),
                    }
                }
                let (expected, masked) = match owners {
                    Some(_) => (mode_of(file.mode.bits(), owners), is),
                    None => (mode_of(file.mode.bits(), owners), is & 0o777),
                };
                if expected != masked {
                    issue(
                        path,
                        Some(kind),
                        Fault::Mode {
                            expected,
                            found: masked,
                        },
                    );
                }
                if let Some(fault) = owner_fault(&found, action, owners) {
                    issue(path, Some(kind), fault);
                }
            }
            Action::SymLink(link) => {
                if !found.file_type().is_symlink() {
                    issue(
                        path,
                        Some(kind),
                        Fault::WrongKind {
                            found: what(&found),
                        },
                    );
                    continue;
                }
                match fs::read_link(&place) {
                    Ok(leads) if leads.as_os_str() == link.target.as_str() => {}
                    Ok(leads) => issue(
                        path,
                        Some(kind),
                        Fault::Target {
                            expected: link.target.as_str().to_string(),
                            found: leads.display().to_string(),
                        },
                    ),
                    Err(error) => issue(path, Some(kind), Fault::Unreadable(error.to_string())),
                }
                if let Some(fault) = owner_fault(&found, action, owners) {
                    issue(path, Some(kind), fault);
                }
            }
            // configure: what a template wrote is verified when configuring is built
            Action::Template(_) => {}
            Action::Signature(_) => {}
        }
    }
    // in the order of the paths, and the faults of one path in the order
    // they were looked for
    issues.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(issues)
}

fn chmod(place: &Path, mode: u32) -> Result<()> {
    fs::set_permissions(place, fs::Permissions::from_mode(mode)).map_err(io_at(place))
}

fn own(place: &Path, action: &Action, owners: Option<&dyn Owners>) -> Result<()> {
    if let (Some(owners), Some((owner, group))) = (owners, owner_of(action)) {
        let (user, group) = ids(owners, owner, group)?;
        // on the thing itself, and never on what a symlink leads to
        lchown(place, Some(user), Some(group)).map_err(io_at(place))?;
    }
    Ok(())
}

/// Make the directories above `place` that are not there, as ones no
/// package lists are made.
fn above(root: &Path, place: &Path) -> Result<()> {
    let Some(parent) = place.parent() else {
        return Ok(());
    };
    let mut missing = Vec::new();
    let mut at = parent;
    while at != root && fs::metadata(at).is_err() {
        missing.push(at.to_path_buf());
        match at.parent() {
            Some(next) => at = next,
            None => break,
        }
    }
    for dir in missing.iter().rev() {
        fs::create_dir(dir).map_err(io_at(dir))?;
        chmod(dir, UNLISTED_DIR)?;
    }
    Ok(())
}

/// Take what is at `place` away where it is not what is to be there, so
/// that something can be made: a directory goes only if it is empty.
fn clear(place: &Path) -> Result<()> {
    match fs::symlink_metadata(place) {
        Ok(found) if found.is_dir() => fs::remove_dir(place).map_err(|_| {
            Error::InTheWay(format!(
                "{}: a directory with something in it is there",
                place.display()
            ))
        }),
        Ok(_) => fs::remove_file(place).map_err(io_at(place)),
        Err(_) => Ok(()),
    }
}

fn repair_dir(root: &Path, dir: &Dir, owners: Option<&dyn Owners>) -> Result<()> {
    let place = root.join(dir.path.as_str());
    if !fs::symlink_metadata(&place).is_ok_and(|found| found.is_dir()) {
        clear(&place)?;
        above(root, &place)?;
        fs::create_dir(&place).map_err(io_at(&place))?;
    }
    own(&place, &Action::Dir(dir.clone()), owners)?;
    chmod(&place, mode_of(dir.mode.bits(), owners))
}

fn repair_link(root: &Path, link: &SymLink, owners: Option<&dyn Owners>) -> Result<()> {
    let place = root.join(link.path.as_str());
    above(root, &place)?;
    if fs::symlink_metadata(&place).is_ok_and(|found| found.is_dir()) {
        clear(&place)?;
    }
    let staged = beside(&place);
    symlink(link.target.as_str(), &staged).map_err(io_at(&staged))?;
    if let Err(error) = own(&staged, &Action::SymLink(link.clone()), owners) {
        let _ = fs::remove_file(&staged);
        return Err(error);
    }
    put(&staged, &place)
}

/// Put a file's owner and permissions right where it is.
fn repair_about(root: &Path, file: &File, owners: Option<&dyn Owners>) -> Result<()> {
    let place = root.join(file.path.as_str());
    // the owner first: changing it takes the bits away
    own(&place, &Action::File(file.clone()), owners)?;
    chmod(&place, mode_of(file.mode.bits(), owners))
}

/// Write a file again, from the package's contents.
fn repair_file(
    root: &Path,
    file: &File,
    contents: &mut dyn Contents,
    owners: Option<&dyn Owners>,
) -> Result<()> {
    let place = root.join(file.path.as_str());
    above(root, &place)?;
    if fs::symlink_metadata(&place).is_ok_and(|found| found.is_dir()) {
        clear(&place)?;
    }
    let staged = beside(&place);
    let written = (|| -> Result<()> {
        let mut out = fs::File::create_new(&staged).map_err(io_at(&staged))?;
        contents.write(file, &mut out)?;
        out.flush().map_err(io_at(&staged))?;
        drop(out);
        own(&staged, &Action::File(file.clone()), owners)?;
        chmod(&staged, mode_of(file.mode.bits(), owners))
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&staged);
        return Err(error);
    }
    put(&staged, &place)
}

/// Put right the `issues` of the package of `manifest` in the tree at
/// `root`: each is one [`verify_files`] gave for it.
///
/// A file whose contents are to be written again is taken from `contents`,
/// which is asked for the first time one is needed, and not at all where
/// none is: it gives the package's contents, or why there are none. A file
/// that only belongs to the wrong owner, or has the wrong permissions, is
/// put right where it is.
///
/// One thing that cannot be put right does not stop the rest: it is given
/// back with why.
pub fn repair_files(
    root: &Path,
    manifest: &Manifest,
    issues: &[Issue],
    contents: &mut dyn FnMut() -> Got,
    owners: Option<&dyn Owners>,
) -> Repaired {
    let mut done = Repaired::default();
    // by path, outermost first: what is above something is there before it
    let mut by_path: BTreeMap<&str, Vec<&Issue>> = BTreeMap::new();
    for issue in issues {
        by_path.entry(issue.path.as_str()).or_default().push(issue);
    }
    let actions: BTreeMap<&str, &Action> = placed(manifest)
        .filter_map(|action| Some((action.path()?.as_str(), action)))
        .collect();
    // asked for once, and what it gave kept
    let mut got: Option<Got> = None;
    for (path, issues) in by_path {
        // What a template wrote is in no archive, and is not put right
        // from one: it is written again by configuring the package. Said
        // here, so that what is at its path is not taken for a directory
        // the package does not list.
        if issues
            .iter()
            .any(|issue| issue.kind == Some(Kind::Template))
        {
            for issue in issues {
                done.unrepaired.push(Unrepaired {
                    issue: issue.clone(),
                    why: "it is written by a template: configure the tree to write it again"
                        .to_string(),
                });
            }
            continue;
        }
        let outcome: std::result::Result<(), String> = match actions.get(path) {
            // a directory the package has something in and does not list
            None => {
                let place = root.join(path);
                (|| -> Result<()> {
                    if !fs::metadata(&place).is_ok_and(|found| found.is_dir()) {
                        clear(&place)?;
                        above(root, &place)?;
                        fs::create_dir(&place).map_err(io_at(&place))?;
                        chmod(&place, UNLISTED_DIR)?;
                    }
                    Ok(())
                })()
                .map_err(|error| error.to_string())
            }
            Some(Action::Dir(dir)) => {
                repair_dir(root, dir, owners).map_err(|error| error.to_string())
            }
            Some(Action::SymLink(link)) => {
                repair_link(root, link, owners).map_err(|error| error.to_string())
            }
            Some(Action::File(file)) => {
                if issues.iter().any(|issue| issue.fault.needs_contents()) {
                    match got.get_or_insert_with(&mut *contents) {
                        Ok(contents) => repair_file(root, file, contents.as_mut(), owners)
                            .map_err(|error| error.to_string()),
                        Err(why) => Err(why.clone()),
                    }
                } else {
                    repair_about(root, file, owners).map_err(|error| error.to_string())
                }
            }
            // configure: what a template wrote is written again by configuring
            Some(Action::Template(_)) => Ok(()),
            Some(Action::Signature(_)) => Ok(()),
        };
        for issue in issues {
            match &outcome {
                Ok(()) => done.repaired.push(issue.clone()),
                Err(why) => done.unrepaired.push(Unrepaired {
                    issue: issue.clone(),
                    why: why.clone(),
                }),
            }
        }
    }
    done
}

impl Tree {
    /// Look at every installed package, or at those `names` names, against
    /// what the tree's database says each has, and give every way the tree
    /// is not that. Nothing is changed, and a tree that was opened to read
    /// is enough.
    ///
    /// # Errors
    ///
    /// [`Error::NotInstalled`] for a name that names nothing installed.
    pub fn verify(&self, names: &[PackageName]) -> Result<Vec<Issue>> {
        let state = self.state()?;
        let mut manifests = Vec::new();
        for installed in state.installed()? {
            let name = installed.id().name().clone();
            if let Some(record) = state.get(&name)? {
                manifests.push((name, record.manifest));
            }
        }
        for name in names {
            if !manifests.iter().any(|(installed, _)| installed == name) {
                return Err(Error::NotInstalled(name.to_string()));
            }
        }
        let listed = directories(manifests.iter().map(|(_, manifest)| manifest));
        let owners = self.is_privileged()?.then_some(MachineOwners);
        let owners = owners.as_ref().map(|owners| owners as &dyn Owners);
        let mut issues = Vec::new();
        for (name, manifest) in &manifests {
            if names.is_empty() || names.contains(name) {
                issues.extend(verify_files(self.root(), manifest, owners, &listed)?);
            }
        }
        // and what their templates wrote when the tree was configured,
        // which is held to what was written and not to an archive
        for (was, fault) in self.rendered_faults()? {
            if names.is_empty() || names.contains(&was.package) {
                issues.push(Issue {
                    package: was.package,
                    path: was.path.to_string(),
                    kind: Some(Kind::Template),
                    fault: match fault {
                        RenderedFault::Missing => Fault::Missing,
                        RenderedFault::NotAFile { found } => Fault::WrongKind { found },
                        RenderedFault::Contents => Fault::Contents,
                    },
                });
            }
        }
        issues.sort();
        Ok(issues)
    }

    /// Put right the `issues`, which [`Tree::verify`] gave. `contents` gives
    /// the contents of a package's files, or why there are none: it is asked
    /// only for a package that has a file to write again.
    ///
    /// Nothing of what is installed changes, so no transaction records it.
    ///
    /// # Errors
    ///
    /// - [`Error::ReadOnly`] if the tree was opened to read.
    /// - [`Error::UnfinishedTransaction`] while a transaction is not
    ///   finished: what it has yet to do would be taken for what is wrong.
    pub fn repair(
        &self,
        issues: &[Issue],
        contents: &mut dyn FnMut(&Manifest) -> Got,
    ) -> Result<Repaired> {
        self.writable()?;
        let state = self.state()?;
        if let Some(unfinished) = state.unfinished()? {
            return Err(Error::UnfinishedTransaction(unfinished.to_string()));
        }
        let owners = self.is_privileged()?.then_some(MachineOwners);
        let owners = owners.as_ref().map(|owners| owners as &dyn Owners);
        let mut by_package: BTreeMap<&PackageName, Vec<Issue>> = BTreeMap::new();
        for issue in issues {
            by_package
                .entry(&issue.package)
                .or_default()
                .push(issue.clone());
        }
        let mut done = Repaired::default();
        for (name, mut issues) in by_package {
            // What a template wrote is written again by evaluating the
            // template, which is not done here: see `Orbital::repair`.
            let (written, placed): (Vec<Issue>, Vec<Issue>) = issues
                .drain(..)
                .partition(|issue| issue.kind == Some(Kind::Template));
            done.unrepaired
                .extend(written.into_iter().map(|issue| {
                    Unrepaired {
                        issue,
                        why: "it is written by a template: configure the tree to write it again"
                            .to_string(),
                    }
                }));
            let issues = placed;
            if issues.is_empty() {
                continue;
            }
            let Some(record) = state.get(name)? else {
                return Err(Error::NotInstalled(name.to_string()));
            };
            let manifest = record.manifest;
            let one = repair_files(
                self.root(),
                &manifest,
                &issues,
                &mut || contents(&manifest),
                owners,
            );
            done.repaired.extend(one.repaired);
            done.unrepaired.extend(one.unrepaired);
        }
        Ok(done)
    }
}
