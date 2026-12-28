//! A repository in a Google Cloud Storage bucket.
//!
//! It is the store an S3 bucket is, kept by Google: the same objects under
//! the same keys, read and written the same way. Nothing about the bucket is
//! configured, and where it is is not asked: a bucket's name is enough.
//!
//! An object that changes, which is metadata, is told from its next version
//! by its generation, the number Cloud Storage gives each version of an
//! object: that is its [`Tag`]. It is written on the condition that it is
//! the generation that was read, or that there is none.
//!
//! The client is Google's own, which is asynchronous. It is driven from here
//! on a runtime of this store's, so that what uses a store need not be.
//!
//! **A store is not to be called on a thread that is running asynchronous
//! tasks:** tokio panics where one runtime is driven from inside another. A
//! program that is asynchronous calls it from a thread for what blocks:
//! tokio's `spawn_blocking`.

use super::key::{ObjectKey, Prefix};
use super::store::{Got, Object, Size, Source, Store, Tag, When, Wrote};
use crate::{Error, Result, error::io_at};
use google_cloud_auth::credentials::Credentials;
use google_cloud_gax::{error::rpc::Code, paginator::ItemPaginator};
use google_cloud_storage::client::{Storage, StorageControl};
use std::{
    fmt,
    io::{self, Write},
    path::Path,
    time::{Duration, SystemTime},
};
use tokio::runtime::Runtime;

/// What a store in Cloud Storage is used with.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum GcsCredentials {
    /// What the machine has, as Google's tools find it: the file
    /// `GOOGLE_APPLICATION_CREDENTIALS` names, what `gcloud` set up for
    /// applications, a workload identity, or the machine's own account
    /// where it runs at Google. With none at all, a repository is read as
    /// anybody may read it, and is not written.
    #[default]
    Ambient,
    /// The key of a service account, as the JSON Google gives for one.
    ServiceAccountKey(String),
}

// A secret is not written out, whoever asks.
impl fmt::Debug for GcsCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GcsCredentials::Ambient => f.write_str("Ambient"),
            GcsCredentials::ServiceAccountKey(_) => f.write_str("ServiceAccountKey(redacted)"),
        }
    }
}

/// Metadata is asked for again each time by whatever serves a bucket.
const CHANGES: &str = "no-cache";
/// An archive never changes: its version and build time are in its name.
const NEVER_CHANGES: &str = "public, max-age=31536000, immutable";
/// How long is waited to find whether the machine has an account of its
/// own, where nothing else says who is asking: a machine that is not at
/// Google has nobody to answer.
const ASKING: Duration = Duration::from_secs(3);
/// How long is waited for credentials that are there to be made good: a
/// token is asked of Google for them.
const MAKING_GOOD: Duration = Duration::from_secs(60);

/// A repository in a bucket.
pub struct GcsStore {
    runtime: Runtime,
    /// What reads and writes objects.
    storage: Storage,
    /// What lists and deletes them, and says what there is of one.
    control: StorageControl,
    /// The bucket, as the client names one: `projects/_/buckets/name`.
    bucket: String,
    /// The bucket's own name.
    name: String,
    /// What every key begins with: empty, or parts with a `/` after each.
    prefix: String,
    /// Whether nothing says who is asking.
    anonymous: bool,
}

impl fmt::Debug for GcsStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GcsStore(gs://{}/{})", self.name, self.prefix)
    }
}

/// What a request that failed was answered with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    /// There is no such object, or no such bucket.
    Missing,
    /// The object is the generation that was said, and was not sent.
    Unchanged,
    /// A condition the request was made on did not hold.
    Unmet,
    /// Whoever asks may not.
    Denied,
    /// Anything else.
    Other,
}

/// What an error of the client is. The client answers over HTTP for what
/// reads and writes an object, and over gRPC for the rest, so an error has
/// a status of one kind or of the other.
fn answer(error: &google_cloud_storage::Error) -> Answer {
    if let Some(status) = error.http_status_code() {
        return match status {
            404 => Answer::Missing,
            304 => Answer::Unchanged,
            412 => Answer::Unmet,
            401 | 403 => Answer::Denied,
            _ => Answer::Other,
        };
    }
    match error.status().map(|status| status.code) {
        Some(Code::NotFound) => Answer::Missing,
        Some(Code::FailedPrecondition | Code::Aborted | Code::AlreadyExists) => Answer::Unmet,
        Some(Code::PermissionDenied | Code::Unauthenticated) => Answer::Denied,
        _ if error.is_authentication() => Answer::Denied,
        _ => Answer::Other,
    }
}

/// Whether the machine has credentials Google's tools would find without
/// asking anything of the network: a file that is named, or the one
/// `gcloud` keeps.
fn has_credentials_file() -> bool {
    if std::env::var_os("GOOGLE_APPLICATION_CREDENTIALS").is_some_and(|path| !path.is_empty()) {
        return true;
    }
    // where Google's client looks for it, and nowhere else
    std::env::var_os("HOME").is_some_and(|home| {
        Path::new(&home)
            .join(".config/gcloud/application_default_credentials.json")
            .is_file()
    })
}

impl GcsStore {
    /// The repository whose root is at `url`: `gs://bucket/path`.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidRepository`] unless the URL is `gs://`, a bucket
    ///   and a path, with no user, query or fragment.
    /// - [`Error::AccessDenied`] if the machine has credentials that cannot
    ///   be used: ones that are wrong or have run out are not taken for
    ///   none.
    pub fn new(url: &str, credentials: GcsCredentials) -> Result<GcsStore> {
        // what is said of a URL is said without the user in it, which may be
        // a secret
        let (scheme, after) = url.split_once("://").unwrap_or(("", url));
        let (authority, path) = match after.find('/') {
            Some(at) => after.split_at(at),
            None => (after, ""),
        };
        let shown = match authority.rsplit_once('@') {
            Some((_, host)) if !scheme.is_empty() => format!("{scheme}://{host}{path}"),
            Some((_, host)) => format!("{host}{path}"),
            None => url.to_string(),
        };
        let bad = |why: &str| Error::InvalidRepository(format!("{shown:?} {why}"));
        let rest = url
            .strip_prefix("gs://")
            .ok_or_else(|| bad("is not a gs URL"))?;
        if authority.contains('@')
            || rest.contains(['?', '#'])
            || rest.chars().any(|c| c.is_control() || c == ' ')
        {
            return Err(bad(
                "must not contain user information, a query, a fragment, spaces or control \
                 characters",
            ));
        }
        let (name, path) = rest.split_once('/').unwrap_or((rest, ""));
        if name.is_empty() {
            return Err(bad("has no bucket"));
        }
        let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let prefix = parts.iter().map(|part| format!("{part}/")).collect();

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let denied = |why: String| Error::AccessDenied(format!("{shown}: {why}"));
        // Credentials are asked for now, so that having none is known, and
        // having ones that cannot be used is said and not taken for none.
        let (found, anonymous) = runtime.block_on(async {
            let anonymous = || google_cloud_auth::credentials::anonymous::Builder::new().build();
            let usable = |credentials: Credentials, limit: Duration| async move {
                let headers = credentials.headers(Default::default());
                match tokio::time::timeout(limit, headers).await {
                    Ok(Ok(_)) => Ok(credentials),
                    Ok(Err(error)) => Err(error.to_string()),
                    Err(_) => Err("no answer when asking for credentials".to_string()),
                }
            };
            match &credentials {
                GcsCredentials::ServiceAccountKey(key) => {
                    let key: serde_json::Value = serde_json::from_str(key)
                        .map_err(|error| denied(format!("the service account key: {error}")))?;
                    let built = google_cloud_auth::credentials::service_account::Builder::new(key)
                        .build()
                        .map_err(|error| denied(error.to_string()))?;
                    Ok((usable(built, MAKING_GOOD).await.map_err(denied)?, false))
                }
                GcsCredentials::Ambient => {
                    let built = google_cloud_auth::credentials::Builder::default().build();
                    match (built, has_credentials_file()) {
                        // a file that is there and cannot be used is said
                        (Err(error), true) => Err(denied(error.to_string())),
                        (Ok(built), true) => {
                            Ok((usable(built, MAKING_GOOD).await.map_err(denied)?, false))
                        }
                        // with no file, what is left is the account of a
                        // machine at Google: one that does not answer is no
                        // credentials, and the repository is read as
                        // anybody may read it
                        (Ok(built), false) => match usable(built, ASKING).await {
                            Ok(found) => Ok((found, false)),
                            Err(_) => Ok((anonymous(), true)),
                        },
                        (Err(_), false) => Ok((anonymous(), true)),
                    }
                }
            }
        })?;
        let failed =
            |error: &dyn fmt::Display| Error::Io(io::Error::other(format!("{shown}: {error}")));
        let (storage, control) = runtime.block_on(async {
            let storage = Storage::builder()
                .with_credentials(found.clone())
                .build()
                .await
                .map_err(|error| failed(&error))?;
            let control = StorageControl::builder()
                .with_credentials(found)
                .build()
                .await
                .map_err(|error| failed(&error))?;
            Ok::<_, Error>((storage, control))
        })?;
        Ok(GcsStore {
            runtime,
            storage,
            control,
            bucket: format!("projects/_/buckets/{name}"),
            name: name.to_string(),
            prefix,
            anonymous,
        })
    }

    fn key(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    /// What a request that failed is, where `Ok(answer)` is an answer that
    /// is no error of its own: whoever asked says what it means.
    fn failed(&self, key: &str, error: google_cloud_storage::Error) -> Result<Answer> {
        let at = format!("gs://{}/{}", self.name, self.key(key));
        match answer(&error) {
            // Cloud Storage says this of an object that is not there, to one
            // who may not list the bucket.
            Answer::Denied if self.anonymous => Ok(Answer::Missing),
            Answer::Denied => Err(Error::AccessDenied(at)),
            Answer::Other => Err(Error::Io(io::Error::other(format!("{at}: {error}")))),
            answer => Ok(answer),
        }
    }

    fn writable(&self) -> Result<()> {
        match self.anonymous {
            true => Err(Error::AccessDenied(format!(
                "gs://{}: no credentials available for writing",
                self.name
            ))),
            false => Ok(()),
        }
    }

    fn cache_control(key: &ObjectKey) -> &'static str {
        match key.ends_with(".opkg") {
            true => NEVER_CHANGES,
            false => CHANGES,
        }
    }

    /// Write the file at `from` under `key`, on the condition that the
    /// object is the generation `only`: 0 is that there is none.
    async fn put(&self, key: &ObjectKey, from: &Path, only: Option<i64>) -> Result<Answer> {
        let file = tokio::fs::File::open(from).await.map_err(io_at(from))?;
        let mut request = self
            .storage
            .write_object(&self.bucket, self.key(key), file)
            .set_cache_control(GcsStore::cache_control(key));
        if let Some(generation) = only {
            request = request.set_if_generation_match(generation);
        }
        // the file is read as it is sent, and again from where a part of it
        // has to be sent again
        match request.send_unbuffered().await {
            Ok(_) => Ok(Answer::Other),
            Err(error) => self.failed(key, error),
        }
    }
}

impl Source for GcsStore {
    fn read(&self, key: &ObjectKey, to: &mut dyn Write) -> Result<bool> {
        Ok(self.read_versioned(key, None, to)? != Got::Missing)
    }

    fn read_versioned(
        &self,
        key: &ObjectKey,
        known: Option<&Tag>,
        to: &mut dyn Write,
    ) -> Result<Got> {
        self.runtime.block_on(async {
            let mut request = self.storage.read_object(&self.bucket, self.key(key));
            // a tag that is no generation is none this store gave: the
            // object is read
            if let Some(generation) = known.and_then(|tag| tag.0.parse::<i64>().ok()) {
                request = request.set_if_generation_not_match(generation);
            }
            let mut found = match request.send().await {
                Ok(found) => found,
                Err(error) => {
                    return match self.failed(key, error)? {
                        Answer::Unchanged => Ok(Got::Unchanged),
                        _ => Ok(Got::Missing),
                    };
                }
            };
            let generation = found.object().generation;
            while let Some(bytes) = found.next().await {
                let bytes =
                    bytes.map_err(|error| Error::Io(io::Error::other(error.to_string())))?;
                to.write_all(&bytes)?;
            }
            Ok(Got::Found(Some(Tag(generation.to_string()))))
        })
    }

    fn size(&self, key: &ObjectKey) -> Result<Size> {
        self.runtime.block_on(async {
            let request = self
                .control
                .get_object()
                .set_bucket(&self.bucket)
                .set_object(self.key(key));
            match request.send().await {
                Ok(found) => Ok(u64::try_from(found.size).map_or(Size::Unknown, Size::Known)),
                Err(error) => {
                    self.failed(key, error)?;
                    Ok(Size::Missing)
                }
            }
        })
    }
}

impl Store for GcsStore {
    fn write(&self, key: &ObjectKey, from: &Path) -> Result<()> {
        self.writable()?;
        self.runtime.block_on(async {
            match self.put(key, from, None).await? {
                Answer::Missing => Err(Error::Io(io::Error::other(format!(
                    "gs://{}/{}: the bucket does not exist",
                    self.name,
                    self.key(key)
                )))),
                _ => Ok(()),
            }
        })
    }

    fn write_if(&self, key: &ObjectKey, from: &Path, when: &When) -> Result<Wrote> {
        self.writable()?;
        let only = match when {
            When::Absent => 0,
            // a tag that is no generation is one the object is not
            When::Is(tag) => match tag.0.parse::<i64>() {
                Ok(generation) => generation,
                Err(_) => return Ok(Wrote::Conflict),
            },
        };
        self.runtime.block_on(async {
            match self.put(key, from, Some(only)).await? {
                // the condition did not hold, or the object has gone
                Answer::Unmet | Answer::Missing | Answer::Unchanged => Ok(Wrote::Conflict),
                _ => Ok(Wrote::Written),
            }
        })
    }

    fn delete(&self, key: &ObjectKey) -> Result<()> {
        self.writable()?;
        self.runtime.block_on(async {
            let request = self
                .control
                .delete_object()
                .set_bucket(&self.bucket)
                .set_object(self.key(key));
            match request.send().await {
                Ok(()) => Ok(()),
                Err(error) => self.failed(key, error).map(|_| ()),
            }
        })
    }

    fn list(&self, prefix: &Prefix) -> Result<Vec<Object>> {
        self.runtime.block_on(async {
            let mut objects = Vec::new();
            let mut items = self
                .control
                .list_objects()
                .set_parent(&self.bucket)
                .set_prefix(self.key(prefix))
                .by_item();
            while let Some(item) = items.next().await {
                let object = match item {
                    Ok(object) => object,
                    Err(error) => {
                        self.failed(prefix, error)?;
                        return Ok(objects);
                    }
                };
                // what the bucket has under a name that is no key is no
                // object of the store
                let Some(key) = object
                    .name
                    .strip_prefix(&self.prefix)
                    .and_then(|key| ObjectKey::new(key).ok())
                else {
                    continue;
                };
                let modified = object
                    .update_time
                    .and_then(|at| SystemTime::try_from(at).ok())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                objects.push(Object {
                    key,
                    size: u64::try_from(object.size).unwrap_or(0),
                    modified,
                });
            }
            objects.sort_by(|a, b| a.key.cmp(&b.key));
            Ok(objects)
        })
    }
}
