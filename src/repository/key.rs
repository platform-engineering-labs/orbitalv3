//! The names a repository gives its objects in an [`ostore`] store.
//!
//! What a repository calls its objects is said here and nowhere else.

use crate::{Id, Platform};
use ostore::{ObjectKey, Prefix};

/// The name of the file that marks a repository's root.
pub const MARKER: &str = ".ops";
/// The name of a platform's metadata.
pub const METADATA_FILE: &str = "metadata.db.zst";

/// The key of the file that marks a repository's root.
pub fn marker_key() -> ObjectKey {
    ObjectKey::new(MARKER).expect("a key")
}

/// The key of a platform's metadata.
pub fn metadata_key(platform: Platform) -> ObjectKey {
    ObjectKey::new(format!("{platform}/{METADATA_FILE}")).expect("a key")
}

/// The key of a package's archive, for a platform.
pub fn archive_key(id: &Id, platform: Platform) -> ObjectKey {
    ObjectKey::new(format!("{platform}/{}", id.archive_name(platform))).expect("a key")
}

/// Whether `key` is the key of an archive.
pub fn is_archive(key: &ObjectKey) -> bool {
    key.as_str().ends_with(".opkg")
}

/// The keys of a platform: its metadata and its archives.
pub fn platform_prefix(platform: Platform) -> Prefix {
    Prefix::new(format!("{platform}/")).expect("a prefix")
}
