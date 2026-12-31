//! What is written when a tree is configured: the files that a package's
//! templates write, which are the package's and are in no archive.

use super::{
    files::{MachineOwners, beside, ids, put},
    open::Tree,
};
use crate::{Error, PackageName, Result, Template, error::io_at, opki::Digest};
use std::{
    fs,
    io::Write,
    os::unix::fs::{PermissionsExt, lchown},
    path::Path,
};

/// A file that is not as it was written: see [`Tree::rendered_faults`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenderedFault {
    /// Nothing is there.
    Missing,
    /// Something that is no file is there: `found` is what is.
    NotAFile { found: &'static str },
    /// What is there is not what was written.
    Contents,
}

impl Tree {
    /// Write what the templates of an installed package came to, each in
    /// the place it says, and record what was written. Whether each was not
    /// there as it is now is what is given, in the order they were given.
    ///
    /// - Each is put in place whole, in the place of what was there: one
    ///   that was changed by hand is written over.
    /// - It is given the mode its template says, and in a tree that root
    ///   owns the user and group too. In any other it is whoever runs
    ///   this, and its mode is without its set-user-id, set-group-id and
    ///   sticky bits, as a package's file is.
    /// - What the package's templates wrote before and write no more is
    ///   removed.
    ///
    /// # Errors
    ///
    /// Before anything is written:
    /// - [`Error::ReadOnly`] if the tree was opened to read.
    /// - [`Error::NotInstalled`] if the package is not installed.
    /// - [`Error::InvalidTree`] where a path is one another package has, or
    ///   another package's template wrote, or is inside the tree's own
    ///   directory; and where a directory is there, or what is above it is
    ///   no directory.
    pub fn write_rendered(
        &mut self,
        package: &PackageName,
        written: &[(Template, Vec<u8>)],
    ) -> Result<Vec<bool>> {
        self.writable()?;
        let paths: Vec<&Template> = written.iter().map(|(template, _)| template).collect();
        self.check_rendered(package, &paths)?;
        let mut state = self.state()?;
        let before = state.rendered()?;
        let owners = self.is_privileged()?.then_some(MachineOwners);
        let mut changed = Vec::new();
        let mut recorded = Vec::new();
        for (template, text) in written {
            let place = self.root().join(template.path.as_str());
            let digest = Digest::of(text);
            let same = fs::symlink_metadata(&place).is_ok_and(|found| found.is_file())
                && fs::read(&place).is_ok_and(|there| there == *text);
            changed.push(!same);
            if let Some(parent) = place.parent() {
                fs::create_dir_all(parent).map_err(io_at(parent))?;
            }
            let staged = beside(&place);
            let done = (|| -> Result<()> {
                let mut out = fs::File::create_new(&staged).map_err(io_at(&staged))?;
                out.write_all(text).map_err(io_at(&staged))?;
                out.flush().map_err(io_at(&staged))?;
                drop(out);
                // the owner first: changing it takes the bits away
                let bits = match &owners {
                    Some(owners) => {
                        let (user, group) =
                            ids(owners, template.owner.as_str(), template.group.as_str())?;
                        lchown(&staged, Some(user), Some(group)).map_err(io_at(&staged))?;
                        u32::from(template.mode.bits()) & 0o7777
                    }
                    None => u32::from(template.mode.bits()) & 0o777,
                };
                fs::set_permissions(&staged, fs::Permissions::from_mode(bits))
                    .map_err(io_at(&staged))
            })();
            if let Err(error) = done {
                let _ = fs::remove_file(&staged);
                return Err(error);
            }
            put(&staged, &place)?;
            recorded.push((template.path.clone(), template.name.clone(), digest));
        }
        // what it wrote before and writes no more goes
        for was in before.iter().filter(|was| was.package == *package) {
            if !written
                .iter()
                .any(|(template, _)| template.path == was.path)
            {
                remove(&self.root().join(was.path.as_str()))?;
            }
        }
        state.set_rendered(package, &recorded)?;
        Ok(changed)
    }

    /// Look for what would stop the templates of an installed package
    /// writing where they say, with nothing written: what
    /// [`Tree::write_rendered`] looks for before it writes anything. It is
    /// here to be asked of every package before any is written.
    ///
    /// # Errors
    ///
    /// - [`Error::NotInstalled`] if the package is not installed.
    /// - [`Error::InvalidTree`] where a path:
    ///   - is inside the tree's own directory;
    ///   - is one two of the templates write;
    ///   - is one the package itself has a directory, a file or a symlink
    ///     at, or is beneath a file or a symlink of it, or has something of
    ///     it beneath;
    ///   - is one another package has, or another package's template wrote;
    ///   - has a directory at it, or something above it that is no
    ///     directory, a symbolic link to one among them.
    pub fn check_rendered(&self, package: &PackageName, written: &[&Template]) -> Result<()> {
        let state = self.state()?;
        let Some(record) = state.get(package)? else {
            return Err(Error::NotInstalled(package.to_string()));
        };
        let apart = [package.clone()];
        let before = state.rendered()?;
        for (at, template) in written.iter().enumerate() {
            let path = template.path.as_str();
            let refused =
                |why: &str| Error::InvalidTree(format!("{path} cannot be written: {why}"));
            if path == super::DATA_DIR || path.starts_with(&format!("{}/", super::DATA_DIR)) {
                return Err(refused("it is in the tree's own directory"));
            }
            if written[..at]
                .iter()
                .any(|other| other.path == template.path)
            {
                return Err(refused("two templates of its package write it"));
            }
            // What the package itself has is not written over: a template
            // of the tree's own may say any path, its package's files among
            // them.
            for action in super::files::placed(&record.manifest) {
                let Some(has) = action.path().map(|has| has.as_str()) else {
                    continue;
                };
                let beneath = path.starts_with(&format!("{has}/"))
                    && !matches!(action, crate::Action::Dir(_));
                if has == path || has.starts_with(&format!("{path}/")) || beneath {
                    return Err(refused(&format!(
                        "its package has a {} at {has}",
                        action.type_name()
                    )));
                }
            }
            if state.needs(path, &apart)? {
                return Err(refused("another package has it"));
            }
            if before
                .iter()
                .any(|was| was.path == template.path && was.package != *package)
            {
                return Err(refused("another package's template wrote it"));
            }
            // What would stop it being written is looked for before any is
            // written: a directory where it is to be, and something that is
            // no directory above it.
            let place = self.root().join(path);
            if fs::symlink_metadata(&place).is_ok_and(|found| found.is_dir()) {
                return Err(refused("a directory is there"));
            }
            for above in template.path.ancestors() {
                let above = self.root().join(above);
                // A symbolic link above it is not followed: where it leads
                // may be outside the tree, and what says the path may be a
                // Treefile, which is not signed.
                let Ok(found) = fs::symlink_metadata(&above) else {
                    continue;
                };
                if found.file_type().is_symlink() {
                    return Err(refused(&format!(
                        "{} is above it, and is a symbolic link",
                        above.display()
                    )));
                }
                if !found.is_dir() {
                    return Err(refused(&format!(
                        "{} is above it, and is not a directory",
                        above.display()
                    )));
                }
            }
        }
        Ok(())
    }

    /// What is wrong with what was written when the tree was configured:
    /// each file that is not there, or is not what was written, with the
    /// package whose template wrote it and the template's name.
    pub fn rendered_faults(&self) -> Result<Vec<(super::Rendered, RenderedFault)>> {
        let mut faults = Vec::new();
        for was in self.state()?.rendered()? {
            let place = self.root().join(was.path.as_str());
            let fault = match fs::symlink_metadata(&place) {
                Err(_) => Some(RenderedFault::Missing),
                Ok(found) if !found.is_file() => Some(RenderedFault::NotAFile {
                    found: super::verify::what(&found),
                }),
                Ok(_) => match fs::File::open(&place)
                    .ok()
                    .and_then(|file| Digest::from_reader(file).ok())
                {
                    Some(digest) if digest == was.digest => None,
                    _ => Some(RenderedFault::Contents),
                },
            };
            if let Some(fault) = fault {
                faults.push((was, fault));
            }
        }
        Ok(faults)
    }
}

/// Remove the file at `place`, if one is there: a directory is left, since
/// it is not what was written.
pub(super) fn remove(place: &Path) -> Result<()> {
    match fs::symlink_metadata(place) {
        Ok(found) if found.is_dir() => Ok(()),
        Ok(_) => match fs::remove_file(place) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(io_at(place)(error)),
            _ => Ok(()),
        },
        Err(_) => Ok(()),
    }
}
