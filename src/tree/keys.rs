//! The user's signing keys.
//!
//! A key is the user's and not a tree's: it is kept in the user's directory
//! for orbital, beside the registry of trees, so that signing needs no tree
//! and nothing a publisher does needs to write to one.
//!
//! Keys are not encrypted. What protects them is that the file and its
//! directory are the user's alone, which is checked each time.

use crate::{Error, Result, error::io_at};
use opki::{Algorithm, Certificate, Domain, KeyId, LeafProfile, PrivateKey, Role, SigningKey};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{fmt, fs, io, path::Path};
use time::OffsetDateTime;

/// What says a SQLite database is a store of signing keys.
pub const KEYS_APPLICATION_ID: i64 = 1_330_795_339;
/// The version of the store's table that this implementation reads and
/// writes.
pub const KEYS_VERSION: i64 = 1;
/// The statements that make the store's table.
pub const KEYS_SCHEMA: &str = include_str!("../../sql/signing.sql");
/// The name of the store, in the user's directory.
pub const KEYS_FILE: &str = "signing.db";

/// What is said of a key without the key itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyInfo {
    /// The publisher the key signs for, which its certificate says.
    pub publisher: Domain,
    pub key_id: KeyId,
    pub algorithm: Algorithm,
    /// The name the certificate has.
    pub name: String,
    pub not_before: OffsetDateTime,
    pub not_after: OffsetDateTime,
}

impl KeyInfo {
    fn of(certificate: &Certificate) -> KeyInfo {
        KeyInfo {
            publisher: certificate.domain().clone(),
            key_id: certificate.key_id(),
            algorithm: certificate.algorithm(),
            name: certificate.name().to_string(),
            not_before: certificate.not_before(),
            not_after: certificate.not_after(),
        }
    }
}

/// A key and its certificate.
pub struct StoredKey {
    pub certificate: Certificate,
    pub key: PrivateKey,
}

// A key is not written out, whoever asks.
impl fmt::Debug for StoredKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "StoredKey({} {}, key redacted)",
            self.certificate.domain(),
            self.certificate.key_id()
        )
    }
}

/// The user's signing keys: one for a publisher.
#[derive(Debug)]
pub struct KeyStore {
    conn: Connection,
}

fn db(error: rusqlite::Error) -> Error {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    match &error {
        rusqlite::Error::SqliteFailure(failure, _)
            if matches!(failure.code, DatabaseCorrupt | NotADatabase) =>
        {
            Error::InvalidKey(format!(
                "the key store is corrupt or not a database: {error}"
            ))
        }
        _ => Error::Database(error.to_string()),
    }
}

/// A key and a certificate go in the store together only if the certificate
/// is a signer's and the key is the certificate's.
fn check(certificate: &Certificate, key: &PrivateKey) -> Result<()> {
    if certificate.role() != Role::Leaf(LeafProfile::Signer) {
        return Err(Error::InvalidKey(format!(
            "certificate {} has role {}: a signer certificate is required",
            certificate.name(),
            certificate.role()
        )));
    }
    if !certificate.matches_key(key) {
        return Err(Error::InvalidKey(format!(
            "the key does not match certificate {}",
            certificate.name()
        )));
    }
    Ok(())
}

/// The store and its directory are the user's alone, or the keys in it are
/// not used: anybody who can read the file has the keys.
#[cfg(unix)]
fn private(dir: &Path, file: &Path) -> Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    for (path, open) in [(dir, 0o077), (file, 0o177)] {
        let about = fs::metadata(path).map_err(io_at(path))?;
        let mode = about.permissions().mode() & 0o777;
        if mode & open != 0 {
            return Err(Error::InvalidKey(format!(
                "{} has mode {mode:04o}, which is too permissive: the key store must be accessible only by its owner",
                path.display()
            )));
        }
        // SAFETY: geteuid takes nothing, changes nothing and cannot fail.
        let me = unsafe { libc::geteuid() };
        if about.uid() != me {
            return Err(Error::InvalidKey(format!(
                "{} is owned by another user",
                path.display()
            )));
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn private(_dir: &Path, _file: &Path) -> Result<()> {
    Ok(())
}

/// What becomes of a key a publisher has already, when another is kept for
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Existing {
    /// It stays, and the other is refused.
    Keep,
    /// It is replaced.
    Replace,
}

impl KeyStore {
    /// Open the store in the user's directory `dir`, if there is one.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidKey`] if the file is not a key store, or it or its
    /// directory can be read by others or is another user's.
    pub fn open(dir: &Path) -> Result<Option<KeyStore>> {
        let file = dir.join(KEYS_FILE);
        if !file.is_file() {
            return Ok(None);
        }
        private(dir, &file)?;
        let conn = Connection::open_with_flags(
            &file,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(db)?;
        let pragma = |name: &str| -> Result<i64> {
            conn.pragma_query_value(None, name, |row| row.get(0))
                .map_err(db)
        };
        if pragma("application_id")? != KEYS_APPLICATION_ID {
            return Err(Error::InvalidKey(format!(
                "{} is not a key store",
                file.display()
            )));
        }
        let version = pragma("user_version")?;
        if version != KEYS_VERSION {
            return Err(Error::UnsupportedVersion(
                u64::try_from(version).unwrap_or(u64::MAX),
            ));
        }
        conn.prepare("SELECT publisher, certificate, key FROM key LIMIT 0")
            .map_err(|error| {
                Error::InvalidKey(format!(
                    "the key store does not have the expected schema: {error}"
                ))
            })?;
        Ok(Some(KeyStore { conn }))
    }

    /// Open the store in `dir`, making an empty one if there is none, with
    /// its directory, both for the user alone.
    pub fn open_or_create(dir: &Path) -> Result<KeyStore> {
        if let Some(store) = KeyStore::open(dir)? {
            return Ok(store);
        }
        fs::create_dir_all(dir).map_err(io_at(dir))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(io_at(dir))?;
        }
        let file = dir.join(KEYS_FILE);
        // A temporary file is made for its user alone. It is put in place
        // whole, so that a store is never found half made.
        let staged = tempfile::NamedTempFile::new_in(dir).map_err(io_at(dir))?;
        {
            let mut conn = Connection::open(staged.path()).map_err(db)?;
            conn.pragma_update(None, "journal_mode", "DELETE")
                .map_err(db)?;
            let tx = conn.transaction().map_err(db)?;
            tx.pragma_update(None, "application_id", KEYS_APPLICATION_ID)
                .map_err(db)?;
            tx.pragma_update(None, "user_version", KEYS_VERSION)
                .map_err(db)?;
            tx.execute_batch(KEYS_SCHEMA).map_err(db)?;
            tx.commit().map_err(db)?;
        }
        staged
            .persist_noclobber(&file)
            .map(|_| ())
            .or_else(|error| match error.error.kind() {
                io::ErrorKind::AlreadyExists => Ok(()),
                _ => Err(io_at(&file)(error.error)),
            })?;
        KeyStore::open(dir)?.ok_or_else(|| io_at(&file)(io::ErrorKind::NotFound.into()))
    }

    /// Keep a key and its certificate, for the publisher the certificate
    /// names. With [`Existing::Replace`], a key the publisher has is
    /// replaced.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidKey`] if the certificate is not a signer's, or the
    ///   key is not the certificate's.
    /// - [`Error::KeyExists`] if the publisher has a key, and it is not to
    ///   be replaced: a publisher has one key in the store.
    pub fn import(
        &mut self,
        certificate: &Certificate,
        key: &PrivateKey,
        existing: Existing,
    ) -> Result<KeyInfo> {
        check(certificate, key)?;
        let publisher = certificate.domain().to_string();
        let tx = self.conn.transaction().map_err(db)?;
        let held: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM key WHERE publisher = ?1)",
                params![publisher],
                |row| row.get(0),
            )
            .map_err(db)?;
        if held && existing == Existing::Keep {
            return Err(Error::KeyExists(publisher));
        }
        tx.execute(
            "INSERT OR REPLACE INTO key (publisher, certificate, key) VALUES (?1, ?2, ?3)",
            params![publisher, certificate.to_pem(), key.to_pkcs8_pem()],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(KeyInfo::of(certificate))
    }

    fn read(publisher: &str, certificate: &str, key: &str) -> Result<StoredKey> {
        let bad = |why: String| Error::InvalidKey(format!("key for {publisher}: {why}"));
        let certificate = Certificate::from_pem(certificate).map_err(|e| bad(e.to_string()))?;
        let key = PrivateKey::from_pkcs8_pem(key).map_err(|e| bad(e.to_string()))?;
        check(&certificate, &key).map_err(|e| bad(e.to_string()))?;
        if certificate.domain().as_str() != publisher {
            return Err(bad(format!(
                "its certificate belongs to {}",
                certificate.domain()
            )));
        }
        Ok(StoredKey { certificate, key })
    }

    /// The key a publisher has, if it has one.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidKey`] if what the store has for the publisher is not
    /// a key and the certificate for it.
    pub fn get(&self, publisher: &Domain) -> Result<Option<StoredKey>> {
        let row: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT certificate, key FROM key WHERE publisher = ?1",
                params![publisher.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(db)?;
        match row {
            Some((certificate, key)) => Ok(Some(KeyStore::read(
                publisher.as_str(),
                &certificate,
                &key,
            )?)),
            None => Ok(None),
        }
    }

    /// Take a publisher's key out of the store.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchKey`] if the publisher has none.
    pub fn remove(&mut self, publisher: &Domain) -> Result<()> {
        let removed = self
            .conn
            .execute(
                "DELETE FROM key WHERE publisher = ?1",
                params![publisher.as_str()],
            )
            .map_err(db)?;
        match removed {
            0 => Err(Error::NoSuchKey(publisher.to_string())),
            _ => Ok(()),
        }
    }

    /// What the store has, in the order of the publishers, without the keys.
    pub fn list(&self) -> Result<Vec<KeyInfo>> {
        let mut statement = self
            .conn
            .prepare("SELECT publisher, certificate, key FROM key ORDER BY publisher")
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(db)?;
        let mut listed = Vec::new();
        for row in rows {
            let (publisher, certificate, key) = row.map_err(db)?;
            let stored = KeyStore::read(&publisher, &certificate, &key)?;
            listed.push(KeyInfo::of(&stored.certificate));
        }
        Ok(listed)
    }
}

// What signs is the key, and a stored key signs as its key does.
impl SigningKey for StoredKey {
    fn algorithm(&self) -> Algorithm {
        self.key.algorithm()
    }

    fn public_key_der(&self) -> Vec<u8> {
        self.key.public_key_der()
    }

    fn sign(&self, message: &[u8]) -> opki::Result<Vec<u8>> {
        self.key.sign(message)
    }
}
