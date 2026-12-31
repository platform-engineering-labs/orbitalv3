//! Repositories: where a publisher keeps packages for others to install.
//!
//! - [`Metadata`] is what a repository says it has for one platform, and in
//!   which channels.
//! - Stores are read and written through [`ostore`]: a directory, memory,
//!   HTTPS, S3, Google Cloud Storage and Azure Blob Storage.
//! - A [`Repository`] is a repository in a store: publishing to it, changing
//!   what is in its channels, and reading and fetching from it.
//!
//! The rules are in `Design.md`, under Repositories.

mod address;
mod key;
mod metadata;
mod repo;

pub use address::{Address, Kind, Named, RepositoryName, find};
pub use key::{
    MARKER, METADATA_FILE, archive_key, is_archive, marker_key, metadata_key, platform_prefix,
};
pub use metadata::{APPLICATION_ID, Channel, Entry, METADATA_VERSION, Metadata, Pruned, SCHEMA};
pub use repo::{
    CACHE_IMMUTABLE, CACHE_MUTABLE, Changed, Check, GRACE, Operations, PlatformRefresh, Published,
    Refresh, Repository, Unverified, platforms,
};
