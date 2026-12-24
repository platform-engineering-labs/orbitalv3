//! Packages that are given as files: an archive at a path, or at a URL.
//!
//! A file that is given takes part in a change as a package of a repository
//! does. Its header joins what there is to install, ahead of every
//! repository, the change asks for that very build, and what it needs is
//! found as for any package. It is verified against its publisher's trust
//! like any other, when the change is applied.

use crate::{Error, Header, Id, Request, Result, archive::Archive, error::io_at, tree::Remote};
use std::{
    fs::File,
    path::{Path, PathBuf},
    str::FromStr,
};

/// A package that was given as a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brought {
    pub id: Id,
    pub header: Header,
    /// Where its archive is.
    pub path: PathBuf,
}

/// What is asked to be installed: a package by its name, or a package
/// that is given, as a file or by a URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallTarget {
    /// A package, by its name, and a version of it where one is said.
    Package(Request),
    /// The archive at a path.
    File(PathBuf),
    /// The archive at a URL.
    Url(String),
}

impl std::fmt::Display for InstallTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InstallTarget::Package(request) => request.fmt(f),
            InstallTarget::File(path) => path.display().fmt(f),
            InstallTarget::Url(url) => f.write_str(url),
        }
    }
}

impl From<crate::Reference> for InstallTarget {
    /// Any version of what is named.
    fn from(reference: crate::Reference) -> InstallTarget {
        InstallTarget::Package(Request {
            reference,
            version: None,
        })
    }
}

impl From<crate::PackageName> for InstallTarget {
    /// Any version of the package.
    fn from(name: crate::PackageName) -> InstallTarget {
        crate::Reference::from(name).into()
    }
}

impl From<PathBuf> for InstallTarget {
    fn from(path: PathBuf) -> InstallTarget {
        InstallTarget::File(path)
    }
}

impl FromStr for InstallTarget {
    type Err = Error;

    /// What has `://` in it is a URL, but a `file://` one, which is the
    /// file. What ends in `.opkg` is a file. Anything else is a package's
    /// name, with a version where one is said.
    fn from_str(text: &str) -> Result<InstallTarget> {
        match text.split_once("://") {
            Some(("file", _)) => Ok(InstallTarget::File(local(text)?)),
            Some(_) => Ok(InstallTarget::Url(text.to_string())),
            None if text.ends_with(".opkg") => Ok(InstallTarget::File(PathBuf::from(text))),
            None => Ok(InstallTarget::Package(text.parse()?)),
        }
    }
}

impl From<Request> for InstallTarget {
    fn from(request: Request) -> InstallTarget {
        InstallTarget::Package(request)
    }
}

/// The path a `file://` URL names.
fn local(url: &str) -> Result<PathBuf> {
    let rest = url.strip_prefix("file://").unwrap_or(url);
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return Err(Error::InvalidRequest(
            url.to_string(),
            "a file URL must contain an absolute local path, like file:///path",
        ));
    }
    Ok(PathBuf::from(path))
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
/// [`Error::Io`] for a file that cannot be read, what [`Fetcher::fetch`](crate::tree::Fetcher::fetch)
/// gives, and [`Error::InvalidArchive`] for what is not a package.
pub fn bring(remote: &dyn Remote, given: &str, dir: &Path) -> Result<Brought> {
    let path = match given.split_once("://") {
        None => PathBuf::from(given),
        Some(("file", _)) => local(given)?,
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
    bring_file(&path)
}

/// A package that was given as the file at `path`: opened, so that what it
/// is is known. Nothing is fetched and nothing is copied.
pub fn bring_file(path: &Path) -> Result<Brought> {
    let archive = Archive::open(File::open(path).map_err(io_at(path))?)?;
    let header = archive.manifest().header().clone();
    Ok(Brought {
        id: header.id()?,
        header,
        path: path.to_path_buf(),
    })
}
