//! Trees: what is installed, and the transactions that changed it.
//!
//! A tree is a directory and what Orbital keeps in it: its configuration,
//! what is installed and the transactions that changed that, the
//! repositories it takes from and the trust of their publishers, and a cache
//! of what was fetched. The rules are in `Design.md`, under Trees.

mod cache;
#[cfg(unix)]
mod change;
mod config;
#[cfg(unix)]
mod files;
mod id;
mod keys;
mod locate;
mod open;
mod progress;
mod refresh;
mod registry;
#[cfg(unix)]
mod rendered;
mod reverse;
mod state;
#[cfg(unix)]
mod sys;
mod trust;
#[cfg(unix)]
mod verify;

pub use cache::{Cleaned, METADATA_DIR, PACKAGES_DIR};
#[cfg(unix)]
pub use change::Packages;
pub use config::{Security, TreeConfig};
#[cfg(unix)]
pub use files::{
    Contents, MachineOwners, Owners, check_files, group_on, install_files, remove_files,
};
pub use id::TransactionId;
pub use keys::{
    Existing, KEYS_APPLICATION_ID, KEYS_FILE, KEYS_SCHEMA, KEYS_VERSION, KeyInfo, KeyStore,
    StoredKey,
};
#[cfg(feature = "engine")]
pub(crate) use locate::records_of;
pub use open::{Access, CACHE_DIR, LOCK_FILE, STATE_FILE, Tree, become_owner, may_write};
pub use progress::{Event, Progress};
pub use refresh::{
    Backends, Fetcher, Provided, RefreshReport, Remote, RepositoryRefresh, Snapshot, TrustLookup,
};
#[cfg(feature = "engine")]
pub(crate) use refresh::{covering, looked_up};
pub use registry::{
    CURRENT, DATA_DIR, Listed, REGISTRY_APPLICATION_ID, REGISTRY_FILE, REGISTRY_SCHEMA,
    REGISTRY_VERSION, Registered, Registry, is_tree, tree_of, user_dir,
};
#[cfg(unix)]
pub use rendered::RenderedFault;
pub use reverse::Reversal;
pub use state::{
    Change, Clash, IntentLayer, IntentRow, Kind, Operation, PROPERTIES, Record, RecordedIntent,
    Rendered, STATE_APPLICATION_ID, STATE_SCHEMA, STATE_UPGRADE_1, STATE_UPGRADE_2,
    STATE_UPGRADE_3, STATE_VERSION, Setting, State, Status, TREE, Transaction,
};
#[cfg(unix)]
pub use sys::{Facts, Limits, SYS, fqdn, limits, listed, meminfo_total};
#[cfg(feature = "engine")]
pub(crate) use trust::held_to;
pub use trust::{RepositoryChange, TrustChange, TrustEntry};
#[cfg(unix)]
pub use verify::{
    Directories, Fault, Got, Issue, Repaired, Unrepaired, directories, repair_files, verify_files,
};
