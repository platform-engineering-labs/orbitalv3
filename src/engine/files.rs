//! Packages that are given as files: an archive at a path, or at a URL.
//!
//! A file that is given takes part in a change as a package of a repository
//! does. Its header joins what there is to install, ahead of every
//! repository, the change asks for that very build, and what it needs is
//! found as for any package. It is verified against its publisher's trust
//! like any other, when the change is applied.

use crate::{Error, Header, Id, Result, archive::Archive, error::io_at, tree::Remote};
use std::{
    fs::File,
    path::{Path, PathBuf},
};

/// A package that was given as a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brought {
    pub id: Id,
    pub header: Header,
    /// Where its archive is.
    pub path: PathBuf,
}

/// Whether what was asked for is a file and not a name: it has `://` in it,
/// or ends in `.opkg`.
pub fn is_file(given: &str) -> bool {
    given.contains("://") || given.ends_with(".opkg")
}

/// Bring the package that `given` is: the archive at a path, at a `file://`
/// URL, or at another URL, which is fetched into `dir` with `remote`. Its
/// header is read. Nothing is verified: that is done when a change that
/// installs it is applied.
///
/// # Errors
///
/// [`Error::Io`] for a file that cannot be read, what [`Remote::fetch`]
/// gives, and [`Error::InvalidArchive`] for what is not a package.
pub fn bring(remote: &dyn Remote, given: &str, dir: &Path) -> Result<Brought> {
    let path = match given.split_once("://") {
        None => PathBuf::from(given),
        Some(("file", rest)) => {
            let path = rest.strip_prefix("localhost").unwrap_or(rest);
            if !path.starts_with('/') {
                return Err(Error::InvalidRequest(
                    given.to_string(),
                    "a file URL names a path on this machine: file:///path",
                ));
            }
            PathBuf::from(path)
        }
        Some(_) => {
            let fetched = tempfile::Builder::new()
                .suffix(".opkg")
                .tempfile_in(dir)
                .map_err(io_at(dir))?;
            let (mut file, path) = fetched.keep().map_err(|error| io_at(dir)(error.error))?;
            remote.fetch(given, &mut file)?;
            log::debug!("fetched {given} to {}", path.display());
            file.sync_all().map_err(io_at(&path))?;
            path
        }
    };
    let archive = Archive::open(File::open(&path).map_err(io_at(&path))?)?;
    let header = archive.manifest().header().clone();
    Ok(Brought {
        id: header.id()?,
        header,
        path,
    })
}
