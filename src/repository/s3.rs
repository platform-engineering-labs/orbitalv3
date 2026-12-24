//! A repository in an S3 bucket.
//!
//! Nothing about the bucket is configured: its region is asked of S3 each
//! time, and there is no endpoint to set, so this is for AWS's S3 and not
//! for other stores that speak its protocol.
//!
//! The client is AWS's own, which is asynchronous. It is driven from here on
//! a runtime of this store's, so that what uses a store need not be.
//!
//! **A store is not to be called on a thread that is running asynchronous
//! tasks:** tokio panics where one runtime is driven from inside another. A
//! program that is asynchronous calls it from a thread for what blocks:
//! tokio's `spawn_blocking`.

use super::key::{ObjectKey, Prefix};
use super::store::{Got, Object, Size, Source, Store, Tag, When, Wrote};
use crate::{Error, Result, error::io_at};
use aws_credential_types::provider::error::CredentialsError;
use aws_sdk_s3::{
    Client,
    config::{Credentials, ProvideCredentials, Region},
    error::SdkError,
    primitives::{ByteStream, Length},
    types::{CompletedMultipartUpload, CompletedPart},
};
use std::{
    fmt,
    io::{self, Write},
    path::Path,
    time::{Duration, SystemTime},
};
use tokio::runtime::Runtime;

/// What a store in S3 is used with.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum S3Credentials {
    /// What the machine has: the environment, a profile, SSO or a role.
    /// With none at all, a repository is read as anybody may read it, and
    /// is not written.
    #[default]
    Ambient,
    /// A profile of AWS's configuration, by name.
    Profile(String),
    Keys {
        access_key_id: String,
        secret_access_key: String,
        session_token: Option<String>,
    },
}

// A secret is not written out, whoever asks.
impl fmt::Debug for S3Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            S3Credentials::Ambient => f.write_str("Ambient"),
            S3Credentials::Profile(name) => write!(f, "Profile({name:?})"),
            S3Credentials::Keys { .. } => f.write_str("Keys(redacted)"),
        }
    }
}

/// An archive larger than this is written in parts.
const MULTIPART_OVER: u64 = 64 << 20;
/// The size of a part.
const PART: u64 = 32 << 20;
/// Metadata is asked for again each time by whatever serves a bucket.
const CHANGES: &str = "no-cache";
/// An archive never changes: its version and build time are in its name.
const NEVER_CHANGES: &str = "public, max-age=31536000, immutable";

/// A repository in a bucket.
pub struct S3Store {
    runtime: Runtime,
    client: Client,
    bucket: String,
    /// What every key begins with: empty, or parts with a `/` after each.
    prefix: String,
    /// Whether nothing says who is asking.
    anonymous: bool,
}

impl fmt::Debug for S3Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "S3Store(s3://{}/{})", self.bucket, self.prefix)
    }
}

/// The status a failed request was answered with, if it was answered.
fn status<E>(error: &SdkError<E>) -> Option<u16> {
    error
        .raw_response()
        .map(|response| response.status().as_u16())
}

impl S3Store {
    /// The repository whose root is at `url`: `s3://bucket/path`.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidRepository`] unless the URL is `s3://`, a bucket
    ///   and a path, with no user, query or fragment, and if there is no
    ///   such bucket.
    /// - [`Error::AccessDenied`] if the machine has credentials that cannot
    ///   be used: ones that have run out are not taken for none.
    pub fn new(url: &str, credentials: S3Credentials) -> Result<S3Store> {
        // what is said of a URL is said without the user in it, which may be
        // a secret: the user is what is before an `@` in what names the
        // host, and an `@` in the path is part of the path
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
            .strip_prefix("s3://")
            .ok_or_else(|| bad("is not an s3 URL"))?;
        if authority.contains('@')
            || rest.contains(['?', '#'])
            || rest.chars().any(|c| c.is_control() || c == ' ')
        {
            return Err(bad(
                "must not contain user information, a query, a fragment, spaces or control \
                 characters",
            ));
        }
        let (bucket, path) = rest.split_once('/').unwrap_or((rest, ""));
        if bucket.is_empty() {
            return Err(bad("has no bucket"));
        }
        let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let prefix = parts.iter().map(|part| format!("{part}/")).collect();

        let region = region_of(bucket).map_err(|why| bad(&why))?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let loader = || {
            let loader = aws_config::from_env().region(Region::new(region.clone()));
            match &credentials {
                S3Credentials::Ambient => loader,
                S3Credentials::Profile(name) => loader.profile_name(name),
                S3Credentials::Keys {
                    access_key_id,
                    secret_access_key,
                    session_token,
                } => loader.credentials_provider(Credentials::new(
                    access_key_id,
                    secret_access_key,
                    session_token.clone(),
                    None,
                    "orbital",
                )),
            }
        };
        let mut config = runtime.block_on(loader().load());
        // Credentials are asked for now, so that having none is known, and
        // having ones that cannot be used is said and not taken for none.
        let found = match config.credentials_provider() {
            Some(provider) => runtime.block_on(provider.provide_credentials()),
            None => Err(CredentialsError::not_loaded(
                "no credentials are configured",
            )),
        };
        let anonymous = match found {
            Ok(_) => false,
            Err(CredentialsError::CredentialsNotLoaded(_))
                if credentials == S3Credentials::Ambient =>
            {
                config = runtime.block_on(loader().no_credentials().load());
                true
            }
            Err(error) => return Err(Error::AccessDenied(format!("{url}: {error}"))),
        };
        Ok(S3Store {
            client: Client::new(&config),
            runtime,
            bucket: bucket.to_string(),
            prefix,
            anonymous,
        })
    }

    fn key(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    /// What a request that failed is, where `Ok(None)` is an object that is
    /// not there.
    fn failed<E: std::error::Error + 'static>(
        &self,
        key: &str,
        error: SdkError<E>,
    ) -> Result<Option<()>> {
        let at = format!("s3://{}/{}", self.bucket, self.key(key));
        match status(&error) {
            Some(404) => Ok(None),
            // S3 says this of an object that is not there, to one who may
            // not list the bucket.
            Some(403) if self.anonymous => Ok(None),
            Some(401 | 403) => Err(Error::AccessDenied(at)),
            _ => {
                let why = aws_sdk_s3::error::DisplayErrorContext(&error);
                Err(Error::Io(io::Error::other(format!("{at}: {why}"))))
            }
        }
    }

    fn writable(&self) -> Result<()> {
        match self.anonymous {
            true => Err(Error::AccessDenied(format!(
                "s3://{}: no credentials available for writing",
                self.bucket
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

    /// Write a file in parts, each read from the file as it is sent.
    async fn write_parts(&self, key: &ObjectKey, from: &Path, size: u64) -> Result<()> {
        let object = self.key(key);
        let failed = |why: String| {
            Error::Io(io::Error::other(format!(
                "s3://{}/{object}: {why}",
                self.bucket
            )))
        };
        let started = self
            .client
            .create_multipart_upload()
            .bucket(&self.bucket)
            .key(&object)
            .cache_control(S3Store::cache_control(key))
            .send()
            .await
            .map_err(|error| failed(aws_sdk_s3::error::DisplayErrorContext(&error).to_string()))?;
        let upload = started.upload_id().unwrap_or_default().to_string();
        let sent = async {
            let mut parts = Vec::new();
            let mut offset = 0;
            while offset < size {
                let length = PART.min(size - offset);
                let body = ByteStream::read_from()
                    .path(from)
                    .offset(offset)
                    .length(Length::Exact(length))
                    .build()
                    .await
                    .map_err(|error| failed(error.to_string()))?;
                let number = parts.len() as i32 + 1;
                let part = self
                    .client
                    .upload_part()
                    .bucket(&self.bucket)
                    .key(&object)
                    .upload_id(&upload)
                    .part_number(number)
                    .body(body)
                    .send()
                    .await
                    .map_err(|error| {
                        failed(aws_sdk_s3::error::DisplayErrorContext(&error).to_string())
                    })?;
                parts.push(
                    CompletedPart::builder()
                        .part_number(number)
                        .set_e_tag(part.e_tag().map(str::to_string))
                        .build(),
                );
                offset += length;
            }
            self.client
                .complete_multipart_upload()
                .bucket(&self.bucket)
                .key(&object)
                .upload_id(&upload)
                .multipart_upload(
                    CompletedMultipartUpload::builder()
                        .set_parts(Some(parts))
                        .build(),
                )
                .send()
                .await
                .map_err(|error| {
                    failed(aws_sdk_s3::error::DisplayErrorContext(&error).to_string())
                })?;
            Ok(())
        };
        let done: Result<()> = sent.await;
        if done.is_err() {
            // what was sent of it is not left to be paid for
            let _ = self
                .client
                .abort_multipart_upload()
                .bucket(&self.bucket)
                .key(&object)
                .upload_id(&upload)
                .send()
                .await;
        }
        done
    }
}

/// The region a bucket is in, which S3 says to anybody who asks.
fn region_of(bucket: &str) -> std::result::Result<String, String> {
    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(30)))
        // the certificates the machine trusts, as a web server is read with
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(super::https::roots())
                .build(),
        )
        .build()
        .new_agent();
    let response = agent
        .head(format!("https://s3.amazonaws.com/{bucket}"))
        .call()
        .map_err(|error| format!("names a bucket whose region could not be determined: {error}"))?;
    if response.status().as_u16() == 404 {
        return Err("names a bucket that does not exist".to_string());
    }
    response
        .headers()
        .get("x-amz-bucket-region")
        .and_then(|region| region.to_str().ok())
        .map(str::to_string)
        .ok_or_else(|| "names a bucket whose region S3 did not report".to_string())
}

impl Source for S3Store {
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
            let mut request = self
                .client
                .get_object()
                .bucket(&self.bucket)
                .key(self.key(key));
            if let Some(tag) = known {
                request = request.if_none_match(&tag.0);
            }
            let mut found = match request.send().await {
                Ok(found) => found,
                Err(error) if status(&error) == Some(304) => return Ok(Got::Unchanged),
                Err(error) => {
                    self.failed(key, error)?;
                    return Ok(Got::Missing);
                }
            };
            let tag = found
                .e_tag()
                .filter(|tag| !tag.is_empty())
                .map(|tag| Tag(tag.to_string()));
            while let Some(bytes) = found
                .body
                .try_next()
                .await
                .map_err(|error| Error::Io(io::Error::other(error.to_string())))?
            {
                to.write_all(&bytes)?;
            }
            Ok(Got::Found(tag))
        })
    }

    fn size(&self, key: &ObjectKey) -> Result<Size> {
        self.runtime.block_on(async {
            let request = self
                .client
                .head_object()
                .bucket(&self.bucket)
                .key(self.key(key));
            match request.send().await {
                Ok(found) => Ok(found
                    .content_length()
                    .and_then(|size| u64::try_from(size).ok())
                    .map_or(Size::Unknown, Size::Known)),
                Err(error) => {
                    self.failed(key, error)?;
                    Ok(Size::Missing)
                }
            }
        })
    }
}

impl Store for S3Store {
    fn write(&self, key: &ObjectKey, from: &Path) -> Result<()> {
        self.writable()?;
        let size = std::fs::metadata(from).map_err(io_at(from))?.len();
        self.runtime.block_on(async {
            if size > MULTIPART_OVER {
                return self.write_parts(key, from, size).await;
            }
            let body = ByteStream::from_path(from)
                .await
                .map_err(|error| io_at(from)(io::Error::other(error.to_string())))?;
            let request = self
                .client
                .put_object()
                .bucket(&self.bucket)
                .key(self.key(key))
                .cache_control(S3Store::cache_control(key))
                .body(body);
            match request.send().await {
                Ok(_) => Ok(()),
                Err(error) => {
                    self.failed(key, error)?;
                    Err(Error::Io(io::Error::other(format!(
                        "s3://{}/{}: the bucket does not exist",
                        self.bucket,
                        self.key(key)
                    ))))
                }
            }
        })
    }

    fn write_if(&self, key: &ObjectKey, from: &Path, when: &When) -> Result<Wrote> {
        self.writable()?;
        self.runtime.block_on(async {
            let body = ByteStream::from_path(from)
                .await
                .map_err(|error| io_at(from)(io::Error::other(error.to_string())))?;
            let request = self
                .client
                .put_object()
                .bucket(&self.bucket)
                .key(self.key(key))
                .cache_control(S3Store::cache_control(key))
                .body(body);
            let request = match when {
                When::Absent => request.if_none_match("*"),
                When::Is(tag) => request.if_match(&tag.0),
            };
            match request.send().await {
                Ok(_) => Ok(Wrote::Written),
                // The condition did not hold: 412. Or another write of the
                // object was under way, 409, which comes to the same.
                // Under `When::Is`, an object that has gone is 404.
                Err(error) if matches!(status(&error), Some(404 | 409 | 412)) => {
                    Ok(Wrote::Conflict)
                }
                Err(error) => {
                    self.failed(key, error)?;
                    Ok(Wrote::Conflict)
                }
            }
        })
    }

    fn delete(&self, key: &ObjectKey) -> Result<()> {
        self.writable()?;
        self.runtime.block_on(async {
            let request = self
                .client
                .delete_object()
                .bucket(&self.bucket)
                .key(self.key(key));
            match request.send().await {
                Ok(_) => Ok(()),
                Err(error) => self.failed(key, error).map(|_| ()),
            }
        })
    }

    fn list(&self, prefix: &Prefix) -> Result<Vec<Object>> {
        self.runtime.block_on(async {
            let mut objects = Vec::new();
            let mut next: Option<String> = None;
            loop {
                let request = self
                    .client
                    .list_objects_v2()
                    .bucket(&self.bucket)
                    .prefix(self.key(prefix))
                    .set_continuation_token(next.take());
                let page = match request.send().await {
                    Ok(page) => page,
                    Err(error) => {
                        self.failed(prefix, error)?;
                        return Ok(objects);
                    }
                };
                for object in page.contents() {
                    // what the bucket has under a name that is no key is no
                    // object of the store
                    let Some(key) = object
                        .key()
                        .and_then(|key| key.strip_prefix(&self.prefix))
                        .and_then(|key| ObjectKey::new(key).ok())
                    else {
                        continue;
                    };
                    let modified = object
                        .last_modified()
                        .and_then(|at| SystemTime::try_from(*at).ok())
                        .unwrap_or(SystemTime::UNIX_EPOCH);
                    objects.push(Object {
                        key,
                        size: u64::try_from(object.size().unwrap_or(0)).unwrap_or(0),
                        modified,
                    });
                }
                match page.next_continuation_token() {
                    Some(token) => next = Some(token.to_string()),
                    None => break,
                }
            }
            objects.sort_by(|a, b| a.key.cmp(&b.key));
            Ok(objects)
        })
    }
}
