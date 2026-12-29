//! Repositories: where a publisher keeps packages for others to install.
//!
//! - [`Metadata`] is what a repository says it has for one platform, and in
//!   which channels.
//! - A [`Store`] is where a repository is kept: a directory, or a bucket.
//!   A [`Source`] is one that is only read.
//! - A [`Repository`] is a repository in a store: publishing to it, changing
//!   what is in its channels, and reading and fetching from it.
//!
//! The rules are in `Design.md`, under Repositories.

mod address;
#[cfg(feature = "azure")]
mod azure;
#[cfg(feature = "gcs")]
mod gcs;
#[cfg(feature = "https")]
mod https;
mod key;
mod metadata;
mod repo;
#[cfg(feature = "s3")]
mod s3;
mod store;

pub use address::{Address, Kind, Named, RepositoryName, find};
#[cfg(feature = "azure")]
pub use azure::{AzureCredentials, AzureStore};
#[cfg(feature = "gcs")]
pub use gcs::{GcsCredentials, GcsStore};
#[cfg(feature = "https")]
pub use https::{HttpAuth, HttpSource};
pub use key::{MARKER, METADATA_FILE, ObjectKey, Prefix};
pub use metadata::{APPLICATION_ID, Channel, Entry, METADATA_VERSION, Metadata, Pruned, SCHEMA};
pub use repo::{
    Changed, Check, GRACE, Operations, PlatformRefresh, Published, Refresh, Repository, Unverified,
    platforms,
};
#[cfg(feature = "s3")]
pub use s3::{S3Credentials, S3Store};
pub use store::{FsStore, Got, MemoryStore, Object, Size, Source, Store, Tag, When, Wrote};
