//! A repository in a store.
//!
//! Every change is made to the metadata of one platform, by reading it,
//! changing a copy and writing the copy back only if the store's is still as
//! it was read. A publisher that finds it changed reads it again and does its
//! work over. Nothing is locked for longer than one write, and a publisher
//! that stops half way leaves a repository that reads as it did before.

use super::address::RepositoryName;
use super::{
    key::{
        MARKER, METADATA_FILE, archive_key, is_archive, marker_key, metadata_key, platform_prefix,
    },
    metadata::{Channel, Entry, Metadata},
};
use crate::{
    Error, Header, Id, Name, Platform, Result, Signature,
    archive::{self, Archive},
    error::io_at,
};
use opki::{Digest, Domain, DomainTrust, KeyId, VerifyPolicy};
use ostore::{Got, Meta, ObjectKey, Prefix, Size, Source, Store, Tag, When, Wrote};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// The largest that metadata may be once it is unpacked. More is refused, so
/// that a small object cannot fill a disk.
const MAX_METADATA: u64 = 1 << 30;
/// How long an archive that no metadata lists is left before it is deleted:
/// long enough that whoever is publishing it has finished.
pub const GRACE: Duration = Duration::from_secs(24 * 60 * 60);
/// How many times a change is tried when others change the repository too.
const TRIES: usize = 5;
/// How hard metadata is compressed: it is written once for each change.
const LEVEL: i32 = 9;
/// Metadata and the repository marker are asked for again each time by
/// whatever serves a bucket.
pub const CACHE_MUTABLE: &str = "no-cache";
/// An archive never changes: its version and build time are in its name.
pub const CACHE_IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// Every platform a repository may have packages for.
pub fn platforms() -> Vec<Platform> {
    [
        "all-all",
        "darwin-all",
        "darwin-arm64",
        "linux-all",
        "linux-arm64",
        "linux-x8664",
    ]
    .iter()
    .map(|text| text.parse().expect("a platform"))
    .collect()
}

/// What refreshing a platform's metadata found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refresh {
    /// The metadata that is kept is the repository's.
    Unchanged,
    /// The repository's metadata was fetched, and is now what is kept.
    Changed,
    /// The repository has nothing for the platform, and nothing is kept.
    Absent,
}

/// What a refresh gave.
#[derive(Debug)]
pub struct PlatformRefresh {
    pub state: Refresh,
    /// The packages the repository lists whose headers did not verify, in
    /// order. They are not in the metadata that is kept. This is empty when
    /// nothing was fetched.
    pub unverified: Vec<Unverified>,
}

/// A package whose header did not verify.
#[derive(Debug)]
pub struct Unverified {
    pub id: Id,
    /// Why not: [`Error::NoValidSignature`], with why each signature failed.
    pub why: Error,
}

/// What checking a platform of a repository found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Check {
    /// The keys of the archives that the metadata does not list, in order.
    pub unlisted: Vec<ObjectKey>,
    /// The packages the metadata lists that have no archive, or one of
    /// another size, in order.
    pub missing: Vec<Id>,
}

/// What says which keys and certificates a header was verified against: a
/// digest of the trust without when it was fetched and when it runs out,
/// which change each time it is fetched and decide nothing that lasts.
fn trust_id(trust: &DomainTrust) -> String {
    let mut lasting = trust.clone();
    // nor does the order the certificates were found in
    lasting
        .certs
        .sort_by_key(|certificate| certificate.key_id());
    lasting.fetched_at = time::OffsetDateTime::UNIX_EPOCH;
    lasting.expires_at = time::OffsetDateTime::UNIX_EPOCH;
    Digest::of(lasting.to_json().as_bytes()).to_string()
}

/// What publishing did to one platform of a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    pub platform: Platform,
    /// The packages the repository did not have, and now has, in order.
    pub added: Vec<Id>,
    /// The packages it had already, in order.
    pub had: Vec<Id>,
    /// The packages that pruning removed, in order. One that was published
    /// just now may be among them, when it is older than those that are kept.
    pub removed: Vec<Id>,
}

/// What a change did to one platform of a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub platform: Platform,
    /// Whether the platform's metadata was changed. It may be with nothing
    /// removed: a package that is taken from one channel and is still in
    /// another stays.
    pub changed: bool,
    /// The packages that were removed from the metadata, in order. Their
    /// archives are deleted later, but for one that was yanked: see
    /// [`Repository::gc`].
    pub removed: Vec<Id>,
}

/// A repository in a store.
#[derive(Clone, Debug)]
pub struct Repository<S> {
    store: S,
    publisher: Domain,
    name: Name,
}

/// What one try at a change did to a copy of a platform's metadata.
struct Step<T> {
    /// Whether the copy was changed, and is to be written back.
    wrote: bool,
    /// The packages the change removed from the metadata.
    removed: Vec<Id>,
    /// What else the change has to say.
    value: T,
}

/// How a change to a platform's metadata ended.
enum Attempt<T> {
    /// The platform has no metadata, and none was to be made.
    Absent,
    /// The change passed the platform over.
    Passed,
    /// The change was made, and written if it changed anything.
    Done(Step<T>),
}

/// Which version of a platform's metadata a draft was made from.
enum Version {
    /// The store had none.
    Absent,
    /// This one.
    Is(Tag),
    /// The store had metadata, and did not say which version it is.
    Unsaid,
}

/// A copy of a platform's metadata that is being changed.
struct Draft {
    // closed before its directory goes
    metadata: Metadata,
    /// The version that was read.
    tag: Version,
    dir: tempfile::TempDir,
}

/// A package that is to be published.
struct Offered {
    path: PathBuf,
    id: Id,
    header: Header,
    signatures: Vec<Signature>,
    size: u64,
}

fn pack(from: &Path, to: &Path) -> Result<()> {
    let mut source = File::open(from).map_err(io_at(from))?;
    let out = File::create(to).map_err(io_at(to))?;
    let mut encoder = zstd::stream::write::Encoder::new(out, LEVEL).map_err(io_at(to))?;
    io::copy(&mut source, &mut encoder).map_err(io_at(to))?;
    encoder.finish().map_err(io_at(to))?;
    Ok(())
}

fn unpack(from: &Path, to: &mut dyn Write) -> Result<()> {
    let bad = |error: io::Error| Error::InvalidMetadata(format!("failed to decompress: {error}"));
    let source = File::open(from).map_err(io_at(from))?;
    let decoder = zstd::stream::read::Decoder::new(source).map_err(bad)?;
    let copied = io::copy(&mut decoder.take(MAX_METADATA + 1), to).map_err(bad)?;
    if copied > MAX_METADATA {
        return Err(Error::InvalidMetadata(
            "decompressed size exceeds the maximum allowed".to_string(),
        ));
    }
    Ok(())
}

impl<S> Repository<S> {
    /// The repository `publisher/name` in `store`, whose root is the
    /// repository's.
    pub fn new(store: S, repository: RepositoryName) -> Repository<S> {
        let RepositoryName { publisher, name } = repository;
        Repository {
            store,
            publisher,
            name,
        }
    }

    /// Which repository it is.
    pub fn repository(&self) -> RepositoryName {
        RepositoryName::new(self.publisher.clone(), self.name.clone())
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn publisher(&self) -> &Domain {
        &self.publisher
    }

    pub fn name(&self) -> &Name {
        &self.name
    }

    /// Metadata is this repository's, for `platform`, or it is not to be
    /// used.
    fn own(&self, metadata: &Metadata, platform: Platform) -> Result<()> {
        if metadata.publisher() != &self.publisher
            || metadata.name() != &self.name
            || metadata.platform() != platform
        {
            return Err(Error::InvalidMetadata(format!(
                "expected {}/{} for {platform}, found {}/{} for {}",
                self.publisher,
                self.name,
                metadata.publisher(),
                metadata.name(),
                metadata.platform()
            )));
        }
        Ok(())
    }
}

impl<S: Source> Repository<S> {
    /// Whether there is a repository in the store.
    pub fn exists(&self) -> Result<bool> {
        Ok(self.store.size(&marker_key())? != Size::Missing)
    }

    fn require(&self) -> Result<()> {
        match self.exists()? {
            true => Ok(()),
            false => Err(Error::NoSuchRepository(format!(
                "{}/{}",
                self.publisher, self.name
            ))),
        }
    }

    /// Bring the copy of a platform's metadata that is kept at `kept` up to
    /// date, with every header in it verified against `trust`, the
    /// publisher's.
    ///
    /// Beside the copy is kept which version it is and which trust it was
    /// verified against, in a file of its name with `.tag` after it.
    /// Metadata that is still that version, for that trust, is not fetched
    /// again.
    ///
    /// What is fetched is checked before it takes the place of what is kept:
    /// it is this repository's, for this platform, and every row keeps the
    /// rules. Then each header is verified with its signatures. A package
    /// whose header does not verify is left out of the copy and said in what
    /// is returned. A package the copy already has, with the same header and
    /// signatures, was verified before and is not verified again.
    ///
    /// While a package is left out, every refresh fetches the metadata and
    /// tries it again, and says so again.
    ///
    /// # Errors
    ///
    /// - [`Error::NoSuchRepository`] if there is no repository in the store.
    /// - [`Error::NotOfRepository`] if the trust is of another publisher.
    /// - opki's `trust-expired` or `trust-too-old` if the trust is not fresh.
    /// - [`Error::InvalidMetadata`] if what is fetched is not this
    ///   repository's metadata. What is kept stays as it was.
    pub fn refresh(
        &self,
        platform: Platform,
        kept: &Path,
        trust: &DomainTrust,
        policy: &VerifyPolicy,
    ) -> Result<PlatformRefresh> {
        self.refresh_covering(platform, kept, trust, policy, &mut |_| Ok(None))
    }

    /// As [`Repository::refresh`], with the trust made to cover the signers
    /// of what is fetched before any of it is verified.
    ///
    /// A publisher's certificates are found a signer at a time, by the key a
    /// signature names, so a trust may not yet have the certificates of the
    /// keys that signed what a repository lists. `cover` is given the keys
    /// that signed the packages that are to be verified, in order. It gives
    /// a trust that has more of them, or `None` to keep the one it was
    /// given. What is fetched is verified against that trust, and the copy
    /// is noted as verified against it.
    ///
    /// `cover` is not called when nothing is fetched, or when every package
    /// that was fetched was verified before.
    ///
    /// # Errors
    ///
    /// As [`Repository::refresh`], and what `cover` gives.
    /// [`Error::NotOfRepository`] if the trust it gives is of another
    /// publisher.
    pub fn refresh_covering(
        &self,
        platform: Platform,
        kept: &Path,
        trust: &DomainTrust,
        policy: &VerifyPolicy,
        cover: &mut dyn FnMut(&BTreeSet<KeyId>) -> Result<Option<DomainTrust>>,
    ) -> Result<PlatformRefresh> {
        if trust.domain != self.publisher {
            return Err(Error::NotOfRepository(format!(
                "the trust data is for {}, but the repository is published by {}",
                trust.domain, self.publisher
            )));
        }
        // Said once here, and not by every header in turn.
        match policy.max_trust_age {
            Some(age) if policy.now - trust.fetched_at > age => {
                return Err(opki::Error::TrustTooOld.into());
            }
            None if policy.now > trust.expires_at => {
                return Err(opki::Error::TrustExpired.into());
            }
            _ => {}
        }
        let trusted = trust_id(trust);

        let dir = kept.parent().unwrap_or(Path::new("."));
        crate::error::make_dirs(dir)?;
        let mut tag_path = OsString::from(kept);
        tag_path.push(".tag");
        let tag_path = PathBuf::from(tag_path);
        // The version, and on the next line the trust. A copy that was
        // verified against another trust is as good as none. The version is
        // empty when something was left out of the copy, so that it is tried
        // again: what did not verify may only have been dated ahead of a
        // clock that was wrong.
        let noted = match kept.is_file() {
            true => fs::read_to_string(&tag_path).ok().and_then(|text| {
                let (tag, against) = text.split_once('\n')?;
                (against == trusted).then(|| tag.to_string())
            }),
            false => None,
        };
        let known = noted.clone().filter(|tag| !tag.is_empty()).map(Tag);
        let done = |state| PlatformRefresh {
            state,
            unverified: Vec::new(),
        };

        let mut packed = tempfile::NamedTempFile::new_in(dir).map_err(io_at(dir))?;
        let got = self.store.read_versioned(
            &metadata_key(platform),
            known.as_ref(),
            packed.as_file_mut(),
        )?;
        let tag = match got {
            Got::Unchanged => return Ok(done(Refresh::Unchanged)),
            Got::Missing => {
                self.require()?;
                for path in [kept, tag_path.as_path()] {
                    match fs::remove_file(path) {
                        Err(error) if error.kind() != io::ErrorKind::NotFound => {
                            return Err(io_at(path)(error));
                        }
                        _ => {}
                    }
                }
                return Ok(done(Refresh::Absent));
            }
            Got::Found(tag) => tag,
        };
        packed.as_file_mut().flush().map_err(io_at(dir))?;
        let mut fetched = tempfile::NamedTempFile::new_in(dir).map_err(io_at(dir))?;
        unpack(packed.path(), fetched.as_file_mut())?;
        fetched.as_file_mut().sync_all().map_err(io_at(dir))?;

        // What the copy has was verified, if it was against this trust.
        let mut before: BTreeMap<String, Entry> = BTreeMap::new();
        if noted.is_some()
            && let Ok(metadata) = Metadata::open_read_only(kept)
            && let Ok(entries) = metadata.all()
        {
            for entry in entries {
                before.insert(entry.id().to_string(), entry);
            }
        }
        let mut unverified = Vec::new();
        let covered;
        let mut trust = trust;
        let mut trusted = trusted;
        {
            let mut metadata = Metadata::open(fetched.path())?;
            self.own(&metadata, platform)?;
            metadata.check()?;
            let mut to_verify = Vec::new();
            let mut signers = BTreeSet::new();
            for entry in metadata.all()? {
                let id = entry.id();
                let verified = before.get(&id.to_string()).is_some_and(|held| {
                    held.header == entry.header && held.signatures == entry.signatures
                });
                if verified {
                    continue;
                }
                signers.extend(entry.signatures.iter().map(Signature::key_id));
                to_verify.push((id, entry));
            }
            if !signers.is_empty()
                && let Some(more) = cover(&signers)?
            {
                if more.domain != self.publisher {
                    return Err(Error::NotOfRepository(format!(
                        "the trust data is for {}, but the repository is published by {}",
                        more.domain, self.publisher
                    )));
                }
                covered = more;
                trust = &covered;
                trusted = trust_id(trust);
            }
            for (id, entry) in to_verify {
                if let Err(why) = entry.header.verify(&entry.signatures, trust, policy) {
                    metadata.forget(&id)?;
                    unverified.push(Unverified { id, why });
                }
            }
        }
        // what is kept is read by whoever uses the tree
        crate::error::readable(fetched.path())?;
        fetched
            .persist(kept)
            .map_err(|error| io_at(kept)(error.error))?;
        let mut staged = tempfile::NamedTempFile::new_in(dir).map_err(io_at(dir))?;
        staged
            .write_all(
                format!(
                    "{}\n{trusted}",
                    // a version that is not said is noted as none, so that
                    // the metadata is fetched the next time
                    match &tag {
                        Some(tag) if unverified.is_empty() => tag.0.as_str(),
                        _ => "",
                    }
                )
                .as_bytes(),
            )
            .map_err(io_at(&tag_path))?;
        crate::error::readable(staged.path())?;
        staged
            .persist(&tag_path)
            .map_err(|error| io_at(&tag_path)(error.error))?;
        Ok(PlatformRefresh {
            state: Refresh::Changed,
            unverified,
        })
    }

    /// Fetch the archive of a package that the metadata lists into `dir`,
    /// under its name, and return where it is. One that is there already is
    /// not fetched again.
    ///
    /// The archive must be the package that was listed: of the size the
    /// metadata says, with the header it says. Whether its signature is good
    /// and its contents are what its manifest says is checked by what opens
    /// it.
    ///
    /// # Errors
    ///
    /// - [`Error::NoSuchPackage`] if the repository does not have the
    ///   archive.
    /// - [`Error::InvalidArchive`] if it is not the package that was listed.
    pub fn fetch(&self, entry: &Entry, dir: &Path) -> Result<PathBuf> {
        let id = entry.id();
        let listed = entry.header.to_json()?;
        let is_listed = |path: &Path| -> Result<bool> {
            let file = File::open(path).map_err(io_at(path))?;
            let size = file.metadata().map_err(io_at(path))?.len();
            let archive = Archive::open(file)?;
            Ok(size == entry.size && archive.manifest().header().to_json()? == listed)
        };
        crate::error::make_dirs(dir)?;
        let dest = dir.join(archive::file_name(&entry.header));
        if dest.is_file() && is_listed(&dest).unwrap_or(false) {
            return Ok(dest);
        }
        let mut fetched = tempfile::NamedTempFile::new_in(dir).map_err(io_at(dir))?;
        let key = archive_key(&id, entry.header.platform());
        if !self.store.read(&key, fetched.as_file_mut())? {
            return Err(Error::NoSuchPackage(id.to_string()));
        }
        fetched.as_file_mut().sync_all().map_err(io_at(&dest))?;
        if !is_listed(fetched.path())? {
            return Err(Error::InvalidArchive(format!(
                "the archive the repository serves for {id} does not match the package listed in \
                 its metadata"
            )));
        }
        crate::error::readable(fetched.path())?;
        fetched
            .persist(&dest)
            .map_err(|error| io_at(&dest)(error.error))?;
        Ok(dest)
    }
}

impl<S: Store> Repository<S> {
    /// Make a repository in the store, which has nothing in it. Nothing is
    /// ever deleted to make one.
    ///
    /// # Errors
    ///
    /// - [`Error::RepositoryExists`] if the store has a repository:
    ///   [`Repository::reset`] is what empties one.
    /// - [`Error::InvalidRepository`] if the store has something in it and
    ///   no repository: it is somebody's, and is not made into one.
    pub fn init(&self) -> Result<()> {
        if self.exists()? {
            return Err(Error::RepositoryExists(format!(
                "repository {}/{} already exists",
                self.publisher, self.name
            )));
        }
        if let Some(object) = self.store.list(&Prefix::all())?.first() {
            return Err(Error::InvalidRepository(format!(
                "cannot create {}/{}: the store already contains {} and is not a repository. A \
                 repository can only be created in an empty store",
                self.publisher, self.name, object.key
            )));
        }
        let empty = tempfile::NamedTempFile::new()?;
        self.store.write(
            &marker_key(),
            empty.path(),
            &Meta::none().cache_control(CACHE_MUTABLE),
        )?;
        Ok(())
    }

    /// Empty the repository that is in the store: everything in it is
    /// deleted, for every platform, and it is a repository with nothing in
    /// it. What was yanked may be published again.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchRepository`] if the store has no repository: what is
    /// in a store that is not one is never deleted.
    pub fn reset(&self) -> Result<()> {
        self.require()?;
        for object in self.store.list(&Prefix::all())? {
            if object.key != MARKER {
                self.store.delete(&object.key)?;
            }
        }
        Ok(())
    }

    /// Delete what a change left behind for a platform: the archives its
    /// metadata does not list that are older than [`GRACE`]. A failure to
    /// do so is no failure of the change: what is not listed harms no
    /// reader, and is deleted the next time.
    fn sweep(&self, platform: Platform) {
        if let Some(before) = SystemTime::now().checked_sub(GRACE) {
            let _ = self.gc(platform, before);
        }
    }

    /// A copy of a platform's metadata to change. `None` if the repository
    /// has none for the platform, unless one is to be made.
    fn draft(&self, platform: Platform, make: bool) -> Result<Option<Draft>> {
        let dir = tempfile::tempdir()?;
        let packed = dir.path().join(METADATA_FILE);
        let path = dir.path().join("metadata.db");
        let mut out = File::create(&packed).map_err(io_at(&packed))?;
        let got = self
            .store
            .read_versioned(&metadata_key(platform), None, &mut out)?;
        drop(out);
        let (tag, metadata) = match got {
            Got::Found(tag) => {
                let mut out = File::create(&path).map_err(io_at(&path))?;
                unpack(&packed, &mut out)?;
                drop(out);
                let version = tag.map_or(Version::Unsaid, Version::Is);
                (version, Metadata::open(&path)?)
            }
            _ if !make => return Ok(None),
            _ => {
                let metadata = Metadata::create(&path, &self.repository(), platform)?;
                (Version::Absent, metadata)
            }
        };
        self.own(&metadata, platform)?;
        Ok(Some(Draft { metadata, tag, dir }))
    }

    /// Write a draft back. `false` if the store's metadata is no longer what
    /// the draft was made from, and nothing was written.
    fn commit(&self, platform: Platform, draft: Draft) -> Result<bool> {
        let Draft { metadata, tag, dir } = draft;
        drop(metadata);
        let packed = dir.path().join(METADATA_FILE);
        pack(&dir.path().join("metadata.db"), &packed)?;
        let when = match tag {
            Version::Is(tag) => When::Is(tag),
            Version::Absent => When::Absent,
            // nothing says whether it is still what was read
            Version::Unsaid => {
                return Err(Error::InvalidRepository(format!(
                    "the store of {}/{} does not report a version for its metadata, so it \
                     cannot be changed without risking the loss of concurrent changes",
                    self.publisher, self.name
                )));
            }
        };
        let wrote = self.store.write_if(
            &metadata_key(platform),
            &packed,
            &when,
            &Meta::none().cache_control(CACHE_MUTABLE),
        )?;
        Ok(wrote == Wrote::Written)
    }

    fn busy(&self, platform: Platform) -> Error {
        Error::Busy(format!("{}/{} for {platform}", self.publisher, self.name))
    }

    fn delete_archives(&self, platform: Platform, removed: &[Id]) -> Result<()> {
        for id in removed {
            self.store.delete(&archive_key(id, platform))?;
        }
        Ok(())
    }

    /// Publish the archives at `archives` in `channels`, and then prune to
    /// `prune` versions of a name in a channel, where 0 keeps everything.
    ///
    /// The packages are published by platform, in the order of the
    /// platforms' names, and each platform's are published whole or not at
    /// all: its archives are written first, and then its metadata.
    ///
    /// - **An archive is written unless the metadata listed the package
    ///   already.** One that is in the store and is not listed may be about
    ///   to be deleted by whoever took it out, so it is not relied on: it is
    ///   written again, which makes it new.
    /// - **What pruning removes is not deleted here.** Its archives are
    ///   deleted once they have been unlisted for [`GRACE`], here or by
    ///   [`Repository::gc`], so that a package that is published again in
    ///   the meantime keeps its archive.
    ///
    /// # Errors
    ///
    /// - [`Error::NoSuchRepository`] if the store has no repository.
    /// - Whatever adding a package to the metadata gives:
    ///   [`Error::NotOfRepository`], [`Error::NoSignature`],
    ///   [`Error::InvalidChannel`], [`Error::Conflict`], [`Error::Yanked`].
    /// - [`Error::Busy`] if others changed the repository each time.
    pub fn publish(
        &self,
        archives: &[PathBuf],
        channels: &[Channel],
        prune: u32,
    ) -> Result<Vec<Published>> {
        self.require()?;
        // said of nothing to publish too
        if channels.is_empty() {
            return Err(Error::InvalidChannel(
                "a package must be published to at least one channel".to_string(),
            ));
        }
        let mut offered: BTreeMap<String, Vec<Offered>> = BTreeMap::new();
        for path in archives {
            let file = File::open(path).map_err(io_at(path))?;
            let size = file.metadata().map_err(io_at(path))?.len();
            let archive = Archive::open(file)?;
            let manifest = archive.manifest();
            let header = manifest.header().clone();
            offered
                .entry(header.platform().to_string())
                .or_default()
                .push(Offered {
                    path: path.clone(),
                    id: header.id()?,
                    signatures: manifest.signatures().cloned().collect(),
                    header,
                    size,
                });
        }

        let mut published = Vec::new();
        for packages in offered.values() {
            let platform = packages[0].header.platform();
            let done = self.attempt(platform, true, false, |metadata| {
                let (mut added, mut had) = (BTreeSet::new(), BTreeSet::new());
                for package in packages {
                    let new = metadata.add(
                        &package.header,
                        &package.signatures,
                        package.size,
                        channels,
                    )?;
                    match new {
                        true => added.insert(&package.id),
                        false => had.insert(&package.id),
                    };
                }
                let removed = metadata.prune(prune)?.removed;
                for package in packages {
                    let key = archive_key(&package.id, platform);
                    if removed.contains(&package.id) {
                        continue;
                    }
                    // one that was listed is not about to be deleted
                    let kept = had.contains(&package.id)
                        && self.store.size(&key)? == Size::Known(package.size);
                    if !kept {
                        self.store.write(
                            &key,
                            &package.path,
                            &Meta::none().cache_control(CACHE_IMMUTABLE),
                        )?;
                    }
                }
                let order = |ids: BTreeSet<&Id>| -> Vec<Id> {
                    let mut ids: Vec<Id> = ids
                        .into_iter()
                        .filter(|id| !removed.contains(id))
                        .cloned()
                        .collect();
                    ids.sort_by(|a, b| {
                        (a.name.name.as_str(), &a.version).cmp(&(b.name.name.as_str(), &b.version))
                    });
                    ids
                };
                Ok(Some(Step {
                    wrote: true,
                    value: (order(added), order(had)),
                    removed,
                }))
            })?;
            // a draft is always made for a platform that is published to
            if let Attempt::Done(step) = done {
                let (added, had) = step.value;
                published.push(Published {
                    platform,
                    added,
                    had,
                    removed: step.removed,
                });
            }
        }
        Ok(published)
    }

    /// Make a change to the metadata of each of `platforms`, or of every
    /// platform the repository has when none is named.
    ///
    /// `change` says whether the platform has what the change is about,
    /// whether it changed anything, and what it removed. For a change that
    /// is about one package, `about`, a platform that does not have it is
    /// passed over when no platform is named, and at least one must have it.
    ///
    /// The archives of what is removed are deleted now only with `delete`,
    /// which is for what cannot be published again. Otherwise they are
    /// deleted once they have been unlisted for [`GRACE`].
    fn each(
        &self,
        platforms: Option<&[Platform]>,
        about: Option<&Id>,
        delete: bool,
        mut change: impl FnMut(Platform, &mut Metadata) -> Result<(bool, Vec<Id>)>,
    ) -> Result<Vec<Changed>> {
        self.require()?;
        let every = platforms.is_none();
        let platforms = platforms.map_or_else(self::platforms, <[Platform]>::to_vec);
        let missing = |id: &Id| Error::NoSuchPackage(id.to_string());
        let mut changed = Vec::new();
        for platform in platforms {
            let done = self.attempt(platform, false, delete, |metadata| {
                match change(platform, metadata) {
                    Ok((wrote, removed)) => Ok(Some(Step {
                        wrote,
                        removed,
                        value: (),
                    })),
                    // a platform that does not have what the change is about
                    // is passed over when none is named
                    Err(Error::NoSuchPackage(_)) if every => Ok(None),
                    Err(error) => Err(error),
                }
            })?;
            match (done, about) {
                (Attempt::Done(step), _) => changed.push(Changed {
                    platform,
                    changed: step.wrote,
                    removed: step.removed,
                }),
                (Attempt::Absent, Some(id)) if !every => return Err(missing(id)),
                (Attempt::Absent | Attempt::Passed, _) => {}
            }
        }
        match about {
            Some(id) if changed.is_empty() => Err(missing(id)),
            _ => Ok(changed),
        }
    }

    /// Make one change to one platform's metadata, as every change is made:
    /// read it with its version, make the change to a copy, write the copy
    /// back on the condition that the store's is still what was read, and do
    /// it over if it was not, [`TRIES`] times at most. Then clear up after
    /// it. Publishing and every other change are this.
    ///
    /// `work` makes the change to the copy, and writes whatever archives it
    /// adds. It gives what it did, or `None` to pass the platform over. It
    /// is run again each time the work is done over, so it starts from the
    /// metadata as it then is.
    ///
    /// - With `make`, a platform that has no metadata starts with empty
    ///   metadata. Without, it is [`Attempt::Absent`].
    /// - The archives of what was removed are deleted now only with
    ///   `delete`, which is for what cannot be published again. Otherwise
    ///   they are left, and what has been unlisted for [`GRACE`] is deleted.
    ///
    /// # Errors
    ///
    /// What `work` gives, and [`Error::Busy`] if others changed the
    /// platform each time.
    fn attempt<T>(
        &self,
        platform: Platform,
        make: bool,
        delete: bool,
        mut work: impl FnMut(&mut Metadata) -> Result<Option<Step<T>>>,
    ) -> Result<Attempt<T>> {
        for _ in 0..TRIES {
            let Some(mut draft) = self.draft(platform, make)? else {
                return Ok(Attempt::Absent);
            };
            let Some(step) = work(&mut draft.metadata)? else {
                return Ok(Attempt::Passed);
            };
            if step.wrote && !self.commit(platform, draft)? {
                continue;
            }
            match delete {
                true => self.delete_archives(platform, &step.removed)?,
                false => self.sweep(platform),
            }
            return Ok(Attempt::Done(step));
        }
        Err(self.busy(platform))
    }

    /// Put a package in a channel, for each of `platforms`, or for every
    /// platform that has it when none is named. Returns the platforms that
    /// have the package.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchPackage`] if a platform that is named does not have
    /// the package, or none has it.
    pub fn add_to_channel(
        &self,
        id: &Id,
        channel: &Channel,
        platforms: Option<&[Platform]>,
    ) -> Result<Vec<Changed>> {
        self.each(platforms, Some(id), false, |_, metadata| {
            Ok((metadata.add_to_channel(id, channel)?, Vec::new()))
        })
    }

    /// Take a package from a channel, as [`Repository::add_to_channel`] puts
    /// it in one. A package taken from its last channel is removed, and its
    /// archive deleted.
    pub fn remove_from_channel(
        &self,
        id: &Id,
        channel: &Channel,
        platforms: Option<&[Platform]>,
    ) -> Result<Vec<Changed>> {
        self.each(platforms, Some(id), false, |_, metadata| {
            // a package that was not in the channel changes nothing
            let taken = metadata.remove_from_channel(id, channel)?;
            Ok((taken.taken > 0 || !taken.removed.is_empty(), taken.removed))
        })
    }

    /// Yank a package, for each of `platforms`, or for every platform that
    /// has it when none is named. Its archive is deleted, and its name and
    /// version are not published again.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchPackage`] if a platform that is named does not have
    /// the package, or none has it.
    pub fn yank(&self, id: &Id, platforms: Option<&[Platform]>) -> Result<Vec<Changed>> {
        // what is yanked is not published again, so nobody is about to
        // rely on its archive
        self.each(platforms, Some(id), true, |_, metadata| {
            Ok((true, metadata.yank(id)?))
        })
    }

    /// Prune each of `platforms`, or every platform the repository has when
    /// none is named, to `count` versions of a name in a channel.
    pub fn prune(&self, count: u32, platforms: Option<&[Platform]>) -> Result<Vec<Changed>> {
        self.each(platforms, None, false, |_, metadata| {
            let pruned = metadata.prune(count)?;
            Ok((pruned.taken > 0, pruned.removed))
        })
    }

    /// Make the metadata say what there is: take out of it every package
    /// whose archive the store does not have, or has at another size, for
    /// each of `platforms`, or for every platform the repository has when
    /// none is named. Returns what was taken out.
    ///
    /// This goes one way. An archive that is gone is not looked for, and one
    /// that no metadata lists is not put in: nothing says which channels it
    /// was in. A package taken out this way was not yanked, and can be
    /// published again.
    pub fn repair(&self, platforms: Option<&[Platform]>) -> Result<Vec<Changed>> {
        self.each(platforms, None, false, |platform, metadata| {
            let mut sizes: BTreeMap<ObjectKey, u64> = BTreeMap::new();
            for object in self.store.list(&platform_prefix(platform))? {
                sizes.insert(object.key, object.size);
            }
            let mut removed = Vec::new();
            for entry in metadata.all()? {
                let id = entry.id();
                if sizes.get(&archive_key(&id, platform)) != Some(&entry.size) {
                    metadata.forget(&id)?;
                    removed.push(id);
                }
            }
            Ok((!removed.is_empty(), removed))
        })
    }

    /// Compare a platform's archives with its metadata, and change nothing.
    ///
    /// An archive that is not listed harms no reader: it is what a publisher
    /// that stopped part way leaves, or one that has not finished, and
    /// [`Repository::gc`] deletes it. A package that is listed and has no
    /// archive cannot be installed.
    pub fn check(&self, platform: Platform) -> Result<Check> {
        self.require()?;
        let mut listed: BTreeMap<ObjectKey, (Id, u64)> = BTreeMap::new();
        if let Some(draft) = self.draft(platform, false)? {
            for entry in draft.metadata.all()? {
                let id = entry.id();
                listed.insert(archive_key(&id, platform), (id, entry.size));
            }
        }
        let mut check = Check::default();
        for object in self.store.list(&platform_prefix(platform))? {
            match listed.remove(&object.key) {
                Some((id, size)) if size != object.size => check.missing.push(id),
                Some(_) => {}
                None if is_archive(&object.key) => check.unlisted.push(object.key.clone()),
                None => {}
            }
        }
        check.missing.extend(listed.into_values().map(|(id, _)| id));
        check.missing.sort_by(|a, b| {
            (a.name.name.as_str(), &a.version).cmp(&(b.name.name.as_str(), &b.version))
        });
        Ok(check)
    }

    /// Delete the archives of a platform that its metadata does not list and
    /// that were last written before `before`. Returns their keys, in order.
    ///
    /// An archive is written before the metadata that lists it, so one that
    /// is not listed may be a publisher's that has not finished: `before` is
    /// to be long enough ago that none is.
    pub fn gc(&self, platform: Platform, before: SystemTime) -> Result<Vec<ObjectKey>> {
        self.require()?;
        let listed: BTreeSet<ObjectKey> = match self.draft(platform, false)? {
            Some(draft) => draft
                .metadata
                .ids()?
                .iter()
                .map(|id| archive_key(id, platform))
                .collect(),
            None => BTreeSet::new(),
        };
        let mut deleted = Vec::new();
        for object in self.store.list(&platform_prefix(platform))? {
            if !object.key.ends_with(".opkg")
                || listed.contains(&object.key)
                || object.modified >= before
            {
                continue;
            }
            // looked at again just before it goes: one that was written
            // since is somebody's who is publishing it
            let still = self.store.list(&object.key.as_prefix())?;
            let old = still
                .iter()
                .any(|now| now.key == object.key && now.modified < before);
            if old {
                self.store.delete(&object.key)?;
                deleted.push(object.key.clone());
            }
        }
        Ok(deleted)
    }
}

/// What changes a repository and keeps it in order, as operations and not
/// as objects of a store.
///
/// A repository in a store does each by reading and writing the store's
/// objects, which is [`Repository`]. A repository behind a server would do
/// each by asking the server, and need never be made to look like a store.
/// What a repository has is read the same way whichever it is: from the
/// copies of its metadata that a tree keeps.
pub trait Operations {
    /// See [`Repository::init`].
    fn init(&self) -> Result<()>;
    /// See [`Repository::reset`].
    fn reset(&self) -> Result<()>;
    /// See [`Repository::publish`].
    fn publish(
        &self,
        archives: &[PathBuf],
        channels: &[Channel],
        prune: u32,
    ) -> Result<Vec<Published>>;
    /// See [`Repository::yank`].
    fn yank(&self, id: &Id, platforms: Option<&[Platform]>) -> Result<Vec<Changed>>;
    /// See [`Repository::add_to_channel`].
    fn add_to_channel(
        &self,
        id: &Id,
        channel: &Channel,
        platforms: Option<&[Platform]>,
    ) -> Result<Vec<Changed>>;
    /// See [`Repository::remove_from_channel`].
    fn remove_from_channel(
        &self,
        id: &Id,
        channel: &Channel,
        platforms: Option<&[Platform]>,
    ) -> Result<Vec<Changed>>;
    /// See [`Repository::prune`].
    fn prune(&self, count: u32, platforms: Option<&[Platform]>) -> Result<Vec<Changed>>;
    /// See [`Repository::check`].
    fn check(&self, platform: Platform) -> Result<Check>;
    /// See [`Repository::repair`].
    fn repair(&self, platforms: Option<&[Platform]>) -> Result<Vec<Changed>>;
    /// See [`Repository::gc`].
    fn gc(&self, platform: Platform, before: SystemTime) -> Result<Vec<ObjectKey>>;
}

impl<S: Store> Operations for Repository<S> {
    fn init(&self) -> Result<()> {
        Repository::init(self)
    }

    fn reset(&self) -> Result<()> {
        Repository::reset(self)
    }

    fn publish(
        &self,
        archives: &[PathBuf],
        channels: &[Channel],
        prune: u32,
    ) -> Result<Vec<Published>> {
        Repository::publish(self, archives, channels, prune)
    }

    fn yank(&self, id: &Id, platforms: Option<&[Platform]>) -> Result<Vec<Changed>> {
        Repository::yank(self, id, platforms)
    }

    fn add_to_channel(
        &self,
        id: &Id,
        channel: &Channel,
        platforms: Option<&[Platform]>,
    ) -> Result<Vec<Changed>> {
        Repository::add_to_channel(self, id, channel, platforms)
    }

    fn remove_from_channel(
        &self,
        id: &Id,
        channel: &Channel,
        platforms: Option<&[Platform]>,
    ) -> Result<Vec<Changed>> {
        Repository::remove_from_channel(self, id, channel, platforms)
    }

    fn prune(&self, count: u32, platforms: Option<&[Platform]>) -> Result<Vec<Changed>> {
        Repository::prune(self, count, platforms)
    }

    fn check(&self, platform: Platform) -> Result<Check> {
        Repository::check(self, platform)
    }

    fn repair(&self, platforms: Option<&[Platform]>) -> Result<Vec<Changed>> {
        Repository::repair(self, platforms)
    }

    fn gc(&self, platform: Platform, before: SystemTime) -> Result<Vec<ObjectKey>> {
        Repository::gc(self, platform, before)
    }
}
