//! Trees: what is installed, and the transactions that changed it.
//!
//! So far this is the id of a transaction. The rules are in `Design.md`,
//! under Trees.

mod config;
mod id;
mod keys;
mod open;
mod registry;
mod state;

pub use config::{Security, TreeConfig};
pub use id::TransactionId;
pub use keys::{
    KEYS_APPLICATION_ID, KEYS_FILE, KEYS_SCHEMA, KEYS_VERSION, KeyInfo, KeyStore, StoredKey,
};
pub use open::{Access, CACHE_DIR, LOCK_FILE, STATE_FILE, Tree, become_owner, may_write};
pub use registry::{
    CURRENT, DATA_DIR, Listed, REGISTRY_APPLICATION_ID, REGISTRY_FILE, REGISTRY_SCHEMA,
    REGISTRY_VERSION, Registered, Registry, TREE_FILE, is_tree, tree_of, user_dir,
};
pub use state::{Clash, Kind, Record, STATE_APPLICATION_ID, STATE_SCHEMA, STATE_VERSION, State};
