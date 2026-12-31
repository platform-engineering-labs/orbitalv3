//! The `.opkg` archive: a package's manifest and the contents of its files, in
//! one file.
//!
//! ```text
//! preamble   16 bytes
//! manifest   the manifest as JSON, compressed
//! payload    the contents of each file, each compressed on its own
//! ```
//!
//! An archive has one form for a given manifest and payload, and nothing in it
//! is unaccounted for: [`Archive::open`] refuses a file with bytes that belong
//! to no part of it.

#[cfg(unix)]
use crate::error::io_at;
use crate::{Action, Error, FORMAT_VERSION, File, Header, Manifest, Result, TreePath};
use opki::{Digest, SigningKey};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use time::OffsetDateTime;
use zstd::zstd_safe::{DCtx, DParameter};

/// What an archive starts with.
pub const MAGIC: [u8; 4] = *b"OPKG";
/// The most bytes a manifest may have as JSON: 64 MiB.
pub const MAX_MANIFEST: u32 = 64 << 20;
/// The compression of the manifest and the payload: Zstandard.
const ZSTD: u8 = 1;
/// How long the preamble is.
const PREAMBLE: u64 = 16;
/// The largest window a reader gives the decompressor: 2^23 bytes, 8 MiB.
/// Data that needs more is refused, so an archive cannot make its reader hold
/// more than that for a file it reads. A writer stays within it at every
/// level it writes with.
const WINDOW_LOG_MAX: u32 = 23;
/// The compression level archives are written with unless another is asked
/// for. A package is built once and fetched many times.
pub const DEFAULT_LEVEL: i32 = 19;
/// The highest compression level an archive is written with. The levels above
/// it want a window larger than a reader allows, and held to that window they
/// make an archive no smaller, with several times the memory.
pub const MAX_LEVEL: i32 = 19;

/// The name of a package's archive: `formae@1.2.3_20261221T093000Z-darwin-arm64.opkg`.
pub fn file_name(header: &Header) -> String {
    crate::name::archive_name(&header.name, &header.version, header.platform())
}

/// An archive that has been opened: its manifest read and its layout checked.
///
/// Opening verifies no signature and reads no file's contents. The manifest
/// says who signed it ([`Manifest::verify`]); [`Archive::check_contents`]
/// says whether the payload is what the manifest describes.
pub struct Archive<R> {
    reader: R,
    manifest: Manifest,
    /// Where the payload starts in the file.
    payload: u64,
    /// What decompresses the files, one after another: made once, since
    /// making one for each file of a package of many small files costs more
    /// than reading them.
    decoder: DCtx<'static>,
}

impl<R: std::fmt::Debug> std::fmt::Debug for Archive<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Archive")
            .field("reader", &self.reader)
            .field("manifest", &self.manifest)
            .field("payload", &self.payload)
            .finish_non_exhaustive()
    }
}

impl<R: Read + Seek> Archive<R> {
    /// Read the preamble and the manifest, and check that the payload is laid
    /// out as the manifest says.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArchive`] when the file is not an archive or breaks the
    /// format's rules, [`Error::UnsupportedVersion`] and
    /// [`Error::UnsupportedCompression`] when it is one this implementation
    /// cannot read, and whatever the manifest breaks of its own rules.
    pub fn open(mut reader: R) -> Result<Archive<R>> {
        let bad = |why: &str| Error::InvalidArchive(why.to_string());
        let length = reader.seek(SeekFrom::End(0))?;
        reader.seek(SeekFrom::Start(0))?;
        if length < PREAMBLE {
            return Err(bad("the file is shorter than the 16-byte preamble"));
        }
        let mut preamble = [0u8; PREAMBLE as usize];
        reader.read_exact(&mut preamble)?;
        if preamble[..4] != MAGIC {
            return Err(bad("the file does not start with OPKG"));
        }
        // the version decides how everything after it is read
        if u64::from(preamble[4]) != FORMAT_VERSION {
            return Err(Error::UnsupportedVersion(u64::from(preamble[4])));
        }
        if preamble[5] != ZSTD {
            return Err(Error::UnsupportedCompression(preamble[5]));
        }
        if preamble[6..8] != [0, 0] {
            return Err(bad("the reserved bytes must be zero"));
        }
        let stored = u32::from_le_bytes(preamble[8..12].try_into().expect("four bytes"));
        let size = u32::from_le_bytes(preamble[12..16].try_into().expect("four bytes"));
        if size > MAX_MANIFEST {
            return Err(bad("the manifest is larger than 64 MiB"));
        }
        if u64::from(stored) > length - PREAMBLE {
            return Err(bad("the manifest extends past the end of the file"));
        }

        // Decompressed as it is read: what an archive says of its sizes
        // makes its reader hold no more than the manifest itself.
        let mut decoder = decoder()?;
        let mut json = Vec::new();
        match unpack(
            &mut decoder,
            (&mut reader).take(u64::from(stored)),
            u64::from(size),
            &mut json,
        ) {
            Ok(_) => {}
            Err(Unpack::Damaged(why)) => {
                return Err(Error::InvalidArchive(format!(
                    "failed to decompress the manifest: {why}"
                )));
            }
            Err(Unpack::Long | Unpack::Short) => {
                return Err(bad(
                    "the manifest size does not match the size recorded in the archive",
                ));
            }
            Err(Unpack::Write(err)) => return Err(err.into()),
        }
        let manifest = Manifest::from_json(&json)?;
        if manifest.to_json().as_bytes() != json {
            return Err(bad("the manifest is not in canonical form"));
        }

        // The payload is the files' contents in the order of the manifest,
        // with nothing before, between or after them.
        let payload = PREAMBLE + u64::from(stored);
        let mut next = 0u64;
        for file in files(&manifest) {
            if file.offset != next {
                return Err(Error::InvalidArchive(format!(
                    "the contents of {} start at offset {} in the payload, expected offset {next}",
                    file.path, file.offset
                )));
            }
            if (file.size == 0) != (file.csize == 0) {
                return Err(Error::InvalidArchive(format!(
                    "{} is {} bytes but takes {} bytes in the payload: an empty file must take none and any other file must take some",
                    file.path, file.size, file.csize
                )));
            }
            next = next
                .checked_add(file.csize)
                .ok_or_else(|| bad("the payload size overflows a 64-bit integer"))?;
        }
        if next != length - payload {
            return Err(Error::InvalidArchive(format!(
                "the payload is {} bytes but the manifest accounts for {next}",
                length - payload
            )));
        }
        Ok(Archive {
            reader,
            manifest,
            payload,
            decoder,
        })
    }

    /// The package's manifest.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Write the contents of the file at `path` to `out`.
    ///
    /// The contents are checked as they are written. A failure can therefore
    /// come after part of them has been written, and what was written is then
    /// not to be used.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchFile`] when the package has no file at `path`: nothing
    /// at all, or a directory or a symlink. [`Error::ContentsMismatch`] when
    /// the payload does not hold what the manifest says the file is.
    pub fn read_file(&mut self, path: &TreePath, out: &mut dyn Write) -> Result<()> {
        let Archive {
            reader,
            manifest,
            payload,
            decoder,
        } = self;
        match manifest.at(path) {
            Some(Action::File(file)) => read_contents(reader, decoder, *payload, file, out),
            _ => Err(Error::NoSuchFile(path.to_string())),
        }
    }

    /// Check that the payload holds every file the manifest describes: each
    /// decompresses to the size and the digest given.
    pub fn check_contents(&mut self) -> Result<()> {
        let Archive {
            reader,
            manifest,
            payload,
            decoder,
        } = self;
        for file in files(manifest) {
            read_contents(reader, decoder, *payload, file, &mut io::sink())?;
        }
        Ok(())
    }

    /// Write the archive again with `manifest` in place of its own, which may
    /// differ only in its signatures. The payload is copied as it is.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidManifest`] when `manifest` differs in more than its
    /// signatures.
    pub fn write_with(&mut self, manifest: &Manifest, out: &mut dyn Write) -> Result<()> {
        if manifest.signing_json() != self.manifest.signing_json() {
            return Err(Error::InvalidManifest(
                "the new manifest differs from the archive's manifest in more than its signatures"
                    .to_string(),
            ));
        }
        self.reader.seek(SeekFrom::Start(self.payload))?;
        write(out, manifest, &mut self.reader, DEFAULT_LEVEL)
    }

    /// Sign the package with `key`, dated `signed_at`, and write the signed
    /// archive to `out`. Returns the manifest written.
    ///
    /// The signature is added to the ones the package has, replacing an earlier
    /// one by the same key.
    pub fn sign(
        &mut self,
        key: &dyn SigningKey,
        signed_at: OffsetDateTime,
        out: &mut dyn Write,
    ) -> Result<Manifest> {
        let mut manifest = self.manifest.clone();
        manifest.sign(key, signed_at)?;
        self.write_with(&manifest, out)?;
        Ok(manifest)
    }

    /// Write the package's directories, files and symlinks beneath `dest`,
    /// which must not exist yet or be an empty directory.
    ///
    /// This is for looking at a package, not for installing one. Files and
    /// directories get the permission bits the manifest gives, without the
    /// set-user-id, set-group-id and sticky bits, and everything is owned by
    /// whoever runs this. Every file is checked against its digest as it is
    /// written. No signature is verified: that is [`Manifest::verify`].
    ///
    /// Nothing is written outside `dest`. A path in a manifest is relative and
    /// has no `..`, nothing in a manifest lies beneath one of its own
    /// symlinks, and `dest` starts empty.
    ///
    /// On an error, what was written so far is left in `dest`.
    #[cfg(unix)]
    pub fn extract(&mut self, dest: &std::path::Path) -> Result<()> {
        use std::fs;
        use std::os::unix::fs::{PermissionsExt, symlink};

        match fs::symlink_metadata(dest) {
            Ok(found) if found.is_dir() => {
                if fs::read_dir(dest).map_err(io_at(dest))?.next().is_some() {
                    return Err(Error::InvalidSource(format!(
                        "the destination {} is not empty",
                        dest.display()
                    )));
                }
            }
            Ok(_) => {
                return Err(Error::InvalidSource(format!(
                    "the destination {} is not a directory",
                    dest.display()
                )));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                fs::create_dir_all(dest).map_err(io_at(dest))?
            }
            Err(err) => return Err(io_at(dest)(err)),
        }

        let Archive {
            reader,
            manifest,
            payload,
            decoder,
        } = self;
        // A directory's mode is set last, innermost first: one that cannot be
        // written to would keep its own contents out.
        let mut directories = Vec::new();
        for action in manifest.contents() {
            // written when a tree is configured, and not from an archive
            if matches!(action, Action::Template(_)) {
                continue;
            }
            let Some(path) = action.path() else { continue };
            let place = dest.join(path.as_str());
            if let Some(parent) = place.parent() {
                fs::create_dir_all(parent).map_err(io_at(parent))?;
            }
            match action {
                Action::Dir(dir) => {
                    fs::create_dir_all(&place).map_err(io_at(&place))?;
                    directories.push((place, dir.mode));
                }
                Action::File(file) => {
                    let mut out = fs::File::create_new(&place).map_err(io_at(&place))?;
                    read_contents(reader, decoder, *payload, file, &mut out)?;
                    out.set_permissions(fs::Permissions::from_mode(u32::from(
                        file.mode.bits() & 0o777,
                    )))
                    .map_err(io_at(&place))?;
                }
                Action::SymLink(link) => {
                    symlink(link.target.as_str(), &place).map_err(io_at(&place))?
                }
                Action::Template(_) | Action::Signature(_) => {}
            }
        }
        for (place, mode) in directories.into_iter().rev() {
            fs::set_permissions(
                &place,
                fs::Permissions::from_mode(u32::from(mode.bits() & 0o777)),
            )
            .map_err(io_at(&place))?;
        }
        Ok(())
    }
}

/// Write the contents of `file` to `out`, from the payload that starts at
/// `payload` in `reader`, and check them as they are written.
fn read_contents<R: Read + Seek>(
    reader: &mut R,
    decoder: &mut DCtx<'static>,
    payload: u64,
    file: &File,
    out: &mut dyn Write,
) -> Result<()> {
    let wrong = |why| Error::ContentsMismatch(file.path.to_string(), why);
    let outcome = if file.size == 0 {
        Ok(Digest::of(&[]))
    } else {
        // the file is one of this archive's, whose layout was checked when
        // it was opened
        reader.seek(SeekFrom::Start(payload + file.offset))?;
        unpack(decoder, reader.take(file.csize), file.size, out)
    };
    match outcome {
        Ok(digest) if digest == file.digest => Ok(()),
        Ok(_) => Err(wrong("the digest does not match the manifest")),
        Err(Unpack::Damaged(_)) => Err(wrong("the data cannot be decompressed")),
        Err(Unpack::Long) => Err(wrong("the data is longer than the size in the manifest")),
        Err(Unpack::Short) => Err(wrong("the data is shorter than the size in the manifest")),
        Err(Unpack::Write(err)) => Err(err.into()),
    }
}

/// What decompresses the manifest and the files, with the window it may use.
fn decoder() -> Result<DCtx<'static>> {
    let failed = |what: &str| Error::Io(io::Error::other(format!("Zstandard: {what}")));
    let mut decoder =
        DCtx::try_create().ok_or_else(|| failed("failed to create a decompressor"))?;
    decoder
        .set_parameter(DParameter::WindowLogMax(WINDOW_LOG_MAX))
        .map_err(|_| failed("failed to set the decompressor window size"))?;
    Ok(decoder)
}

/// The manifest's files, in the order their contents are in the payload.
fn files(manifest: &Manifest) -> impl Iterator<Item = &File> {
    manifest.contents().filter_map(|action| match action {
        Action::File(file) => Some(file),
        _ => None,
    })
}

/// Write an archive: the preamble, `manifest`, and then `payload`, which
/// already holds the compressed contents the manifest describes.
pub(crate) fn write(
    out: &mut dyn Write,
    manifest: &Manifest,
    payload: &mut dyn Read,
    level: i32,
) -> Result<()> {
    let json = manifest.to_json();
    let size = u32::try_from(json.len())
        .ok()
        .filter(|size| *size <= MAX_MANIFEST)
        .ok_or_else(|| Error::InvalidArchive("the manifest is larger than 64 MiB".to_string()))?;
    let mut packed = encoder(Vec::new(), level)?;
    packed.write_all(json.as_bytes())?;
    let packed = packed.finish()?;
    let stored = u32::try_from(packed.len())
        .map_err(|_| Error::InvalidArchive("the manifest is larger than 64 MiB".to_string()))?;

    let mut preamble = [0u8; PREAMBLE as usize];
    preamble[..4].copy_from_slice(&MAGIC);
    preamble[4] = FORMAT_VERSION as u8;
    preamble[5] = ZSTD;
    preamble[8..12].copy_from_slice(&stored.to_le_bytes());
    preamble[12..16].copy_from_slice(&size.to_le_bytes());
    out.write_all(&preamble)?;
    out.write_all(&packed)?;
    io::copy(payload, out)?;
    out.flush()?;
    Ok(())
}

/// What compresses the manifest and the files into `out`, at `level`, which
/// is held to the levels an archive is written with. None of those uses a
/// window larger than a reader allows.
pub(crate) fn encoder<W: Write>(
    out: W,
    level: i32,
) -> io::Result<zstd::stream::write::Encoder<'static, W>> {
    zstd::stream::write::Encoder::new(out, level.clamp(1, MAX_LEVEL))
}

/// Why compressed data did not come to what was expected.
enum Unpack {
    /// It is not Zstandard data, is cut short, or needs too large a window.
    Damaged(String),
    /// It decompresses to more bytes than expected.
    Long,
    /// It decompresses to fewer.
    Short,
    /// The contents could not be written where they were to go.
    Write(io::Error),
}

/// Decompress all of `packed` into `out` with `decoder`, which is left ready
/// for the next. It must come to exactly `size` bytes. Returns their digest.
fn unpack(
    decoder: &mut DCtx<'static>,
    packed: impl Read,
    size: u64,
    out: &mut dyn Write,
) -> std::result::Result<Digest, Unpack> {
    // Whatever the last use left unread is dropped: `with_context` starts
    // anew. The window stays as it was set.
    let decoder = zstd::stream::read::Decoder::with_context(
        BufReader::with_capacity(DCtx::in_size(), packed),
        decoder,
    );
    let mut copy = Copy {
        decoder,
        out,
        left: size,
        stopped: None,
    };
    match Digest::from_reader(&mut copy) {
        Ok(_) if copy.left > 0 => Err(Unpack::Short),
        Ok(digest) => Ok(digest),
        Err(err) => Err(copy
            .stopped
            .unwrap_or_else(|| Unpack::Damaged(err.to_string()))),
    }
}

/// Reads decompressed data, writing each piece to `out` as it passes, and
/// stops at the first thing that goes wrong, keeping what it was.
struct Copy<'a, D> {
    decoder: D,
    out: &'a mut dyn Write,
    /// How many more bytes are expected.
    left: u64,
    stopped: Option<Unpack>,
}

impl<D: Read> Read for Copy<'_, D> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let stop = |copy: &mut Self, why| {
            copy.stopped = Some(why);
            Err(io::Error::other("stopped"))
        };
        let count = match self.decoder.read(buffer) {
            Ok(count) => count,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => return Err(err),
            Err(err) => return stop(self, Unpack::Damaged(err.to_string())),
        };
        if count as u64 > self.left {
            return stop(self, Unpack::Long);
        }
        self.left -= count as u64;
        if let Err(err) = self.out.write_all(&buffer[..count]) {
            return stop(self, Unpack::Write(err));
        }
        Ok(count)
    }
}
