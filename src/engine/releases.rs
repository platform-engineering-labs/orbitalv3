//! The releases of a package: what there is of a name with the builds of one
//! release taken together, and how each stands to what is installed.

use crate::{
    BuildTime, Error, Header, Id, PackageName, Result, Version,
    solve::Installed,
    tree::{Change, Operation},
};
use std::{cmp::Ordering, collections::BTreeMap};

/// How a release stands to the release that is installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// It is the release the installed build is of.
    Installed,
    /// It comes after the installed release.
    Newer,
    /// It comes before the installed release.
    Older,
}

impl Standing {
    pub fn as_str(self) -> &'static str {
        match self {
            Standing::Installed => "installed",
            Standing::Newer => "newer",
            Standing::Older => "older",
        }
    }
}

impl std::fmt::Display for Standing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A release of a package: a version without its build time, and the builds
/// there are of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    version: Version,
    preferred: Header,
    built_at: BuildTime,
    builds: Vec<Header>,
    standing: Option<Standing>,
}

impl Release {
    /// The release: a version that has no build time.
    pub fn version(&self) -> &Version {
        &self.version
    }

    /// Its preferred build, which is what installing the release installs:
    /// the best of its builds that there are to install, one of a
    /// repository that comes first in the trust list and of those the
    /// newer. Where no repository has the release and it is here because a
    /// build of it is installed, that build.
    pub fn preferred(&self) -> &Header {
        &self.preferred
    }

    /// Every build of the release, the newest first, each once. The build
    /// that is installed is among them though no repository has it.
    pub fn builds(&self) -> &[Header] {
        &self.builds
    }

    /// When [`Release::preferred`] was built.
    pub fn built_at(&self) -> BuildTime {
        self.built_at
    }

    /// How it stands to the release that is installed, or `None` where
    /// nothing of the name is installed.
    pub fn standing(&self) -> Option<Standing> {
        self.standing
    }

    /// Whether it is the release the installed build is of.
    pub fn is_installed(&self) -> bool {
        self.standing == Some(Standing::Installed)
    }
}

/// The releases of a package: what is installed of the name and what there
/// is to install of it, with the builds of one release taken together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Releases {
    name: PackageName,
    releases: Vec<Release>,
    installed: Option<Installed>,
    update: Option<Id>,
}

/// When a header was built.
fn built(header: &Header) -> Result<BuildTime> {
    header.version.build_time.ok_or_else(|| {
        Error::InvalidHeader(format!("the version {} has no build time", header.version))
    })
}

impl Releases {
    /// The releases of `name`, from plain values: the package of the name
    /// that is installed, if one is, and the packages of the name there are
    /// to install, the best first, as
    /// [`Pool::candidates`](crate::solve::Pool::candidates) gives them.
    /// Nothing is read.
    ///
    /// - **A release** is the builds whose versions are the same without
    ///   their build times. They are listed the newest release first.
    /// - **Its preferred build** is the first of its builds among
    ///   `candidates`, and not the one that was built last where those are
    ///   not the same.
    /// - **The installed build** is a build of its release whether or not it
    ///   is among `candidates`. One that is among them is listed once.
    /// - **What an update would move to** is the first of `candidates`,
    ///   where it is newer than the installed build and the installed
    ///   package is not frozen. The first is the best of the first
    ///   repository that has the name: where that has nothing newer there is
    ///   no update, whatever a later repository has, and an update does not
    ///   move a package back.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidHeader`] for a header whose version has no build
    /// time.
    pub fn of(
        name: PackageName,
        installed: Option<&Installed>,
        candidates: &[Header],
    ) -> Result<Releases> {
        // the builds of each release, in the order of the candidates
        let mut grouped: BTreeMap<Version, Vec<&Header>> = BTreeMap::new();
        for header in candidates {
            built(header)?;
            let builds = grouped.entry(header.version.release()).or_default();
            if !builds.iter().any(|held| held.version == header.version) {
                builds.push(header);
            }
        }
        if let Some(held) = installed {
            let header = held.header();
            built(header)?;
            let builds = grouped.entry(header.version.release()).or_default();
            if !builds.iter().any(|one| one.version == header.version) {
                builds.push(header);
            }
        }
        let held_release = installed.map(|held| held.header().version.release());
        let mut releases = Vec::new();
        // the newest release first
        for (version, found) in grouped.into_iter().rev() {
            let Some(preferred) = found.first() else {
                continue;
            };
            let preferred = (*preferred).clone();
            let built_at = built(&preferred)?;
            let mut builds: Vec<Header> = found.into_iter().cloned().collect();
            builds.sort_by(|one, other| other.version.cmp(&one.version));
            let standing = held_release.as_ref().map(|held| match version.cmp(held) {
                Ordering::Equal => Standing::Installed,
                Ordering::Greater => Standing::Newer,
                Ordering::Less => Standing::Older,
            });
            releases.push(Release {
                version,
                preferred,
                built_at,
                builds,
                standing,
            });
        }
        // the best there is, where it is newer than what is installed
        let update = match installed {
            Some(held) if !held.frozen => {
                let version = &held.header().version;
                match candidates.first() {
                    Some(best) if best.version > *version => Some(best.id()?),
                    _ => None,
                }
            }
            _ => None,
        };
        Ok(Releases {
            name,
            releases,
            installed: installed.cloned(),
            update,
        })
    }

    /// The package they are the releases of.
    pub fn name(&self) -> &PackageName {
        &self.name
    }

    /// The releases, the newest first.
    pub fn as_slice(&self) -> &[Release] {
        &self.releases
    }

    /// The releases, the newest first.
    pub fn iter(&self) -> std::slice::Iter<'_, Release> {
        self.releases.iter()
    }

    /// Whether there is no release at all: nothing of the name is installed
    /// and there is nothing of it to install.
    pub fn is_empty(&self) -> bool {
        self.releases.is_empty()
    }

    /// The release the installed build is of, where a package of the name
    /// is installed.
    pub fn installed(&self) -> Option<&Release> {
        self.releases.iter().find(|release| release.is_installed())
    }

    /// The build that is installed, which says whether it is frozen.
    pub fn installed_build(&self) -> Option<&Installed> {
        self.installed.as_ref()
    }

    /// The newest release. A pre-release is a release like any other: which
    /// of them a tree has to choose from is what its channels say.
    pub fn newest(&self) -> Option<&Release> {
        self.releases.first()
    }

    /// The release an update would move to, if there is an update: see
    /// [`Releases::update_build`]. It is the installed release itself where
    /// the update is another build of it.
    pub fn update(&self) -> Option<&Release> {
        let build = self.update.as_ref()?;
        self.find(build.version())
    }

    /// The build an update would try to put in the place of the one that is
    /// installed: the best there is to install, where it is newer than it
    /// and the installed one is not frozen. Another
    /// build of the installed release is an update, as another release is.
    /// With nothing installed there is none. Whether what it needs can be
    /// had is what proposing the change says.
    pub fn update_build(&self) -> Option<&Id> {
        self.update.as_ref()
    }

    /// The release a version names. A version without a build time names
    /// the release it is. One with a build time names the release that has
    /// that very build, and none where no release has it.
    pub fn find(&self, version: &Version) -> Option<&Release> {
        self.releases
            .iter()
            .find(|release| match version.is_build() {
                true => release.builds.iter().any(|build| build.version == *version),
                false => release.version == *version,
            })
    }

    /// The newest release that is at least `minimum`, by major, minor and
    /// patch alone: neither its pre-release nor the minimum's is looked at,
    /// so `2.0.0-rc.1` is at least `2.0.0`.
    pub fn newest_at_least(&self, minimum: &Version) -> Option<&Release> {
        let least = (minimum.major, minimum.minor, minimum.patch);
        self.releases.iter().find(|release| {
            let version = &release.version;
            (version.major, version.minor, version.patch) >= least
        })
    }
}

impl<'a> IntoIterator for &'a Releases {
    type Item = &'a Release;
    type IntoIter = std::slice::Iter<'a, Release>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// What a change does to one package: the build it has before, and the
/// build it has after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageChange {
    name: PackageName,
    from: Option<Version>,
    to: Option<Version>,
}

impl PackageChange {
    /// The package.
    pub fn name(&self) -> &PackageName {
        &self.name
    }

    /// The version that is removed, with its build time, or `None` where
    /// the package was not installed.
    pub fn from(&self) -> Option<&Version> {
        self.from.as_ref()
    }

    /// The version that is installed, with its build time, or `None` where
    /// the package is removed.
    pub fn to(&self) -> Option<&Version> {
        self.to.as_ref()
    }

    /// Whether the package comes new: nothing of the name was installed.
    pub fn is_install(&self) -> bool {
        self.from.is_none() && self.to.is_some()
    }

    /// Whether the package goes, and nothing of the name comes in its
    /// place.
    pub fn is_removal(&self) -> bool {
        self.from.is_some() && self.to.is_none()
    }

    /// Whether one build takes the place of another: a newer release, an
    /// older one, or another build of the same release.
    pub fn is_change(&self) -> bool {
        matches!((&self.from, &self.to), (Some(from), Some(to)) if from != to)
    }

    /// What operations do to each package they are about, in the order of
    /// the names: an operation that removes a build of a name and one that
    /// installs a build of it are one change of that name.
    pub fn of(operations: &[Operation]) -> Vec<PackageChange> {
        let mut changes: BTreeMap<&PackageName, PackageChange> = BTreeMap::new();
        for operation in operations {
            let package = &operation.package;
            let change = changes
                .entry(package.name())
                .or_insert_with(|| PackageChange {
                    name: package.name().clone(),
                    from: None,
                    to: None,
                });
            match operation.change {
                Change::Install => change.to = Some(package.version().clone()),
                Change::Remove => change.from = Some(package.version().clone()),
            }
        }
        changes.into_values().collect()
    }
}
