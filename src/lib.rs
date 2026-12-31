//! Orbital is a packaging system: signed archives, repositories in buckets,
//! and publishers whose keys are found through DNS.
//!
//! This crate is being built a layer at a time. The library is whole, and
//! the command line, `ops`, is to come. It holds:
//!
//! - **The model:** what a package is called, its version and platform, what
//!   it requires and contains, and the signatures over it. Nothing in the
//!   model reads a file or a clock.
//! - **Archives** ([`archive`], [`build`]): the `.opkg` file a package is, and
//!   reading, checking, extracting, building and signing one. Behind the
//!   `archive` feature.
//! - **Opkgfiles** ([`opkgfile`]): what a package is, written in Pkl by its
//!   author and evaluated in process. Behind the `pkl` feature.
//! - **Solving** ([`solve`]): which packages to install and remove so that
//!   what is asked for is done. Behind the `solve` feature.
//! - **Repositories** ([`repository`]): where packages are published, in a
//!   directory, on a web server or in a bucket, and what is in which
//!   channel. Behind the `repository` feature, with `https` and `s3` for
//!   where one is.
//! - **Trees** ([`tree`]): what is installed, the transactions that changed
//!   it, and the publishers and repositories it trusts. Behind the `tree`
//!   feature.
//! - **The engine** ([`engine`]): what makes the rest one thing, for a
//!   program that embeds Orbital. [`engine::Orbital`] is where such a
//!   program begins. Behind the `engine` feature, with `dns` for what looks
//!   a publisher's trust up.
//!
//! The rules are in `Design.md`, tightly enough that
//! [orbital-go](https://github.com/platform-engineering-labs/orbital-go)
//! behaves the same, and `testdata/vectors` pins them.
//!
//! ```
//! use orbital::{Manifest, Request, Requirement};
//!
//! // what a person types, before the publisher of `formae` is known
//! let request: Request = "formae@1.2.3".parse()?;
//! assert!(request.reference.publisher.is_none());
//!
//! // the same once it is
//! let requirement: Requirement = request.requirement("platform.engineering/formae".parse()?);
//! assert!(requirement.is_met_by(&"1.2.3_20261221T093000Z".parse()?));
//! assert!(!requirement.is_met_by(&"1.2.4_20261221T093000Z".parse()?));
//!
//! // a manifest is read strictly and written one way, which is what is signed
//! let manifest = Manifest::from_json(br#"{
//!     "v": 1, "name": "formae", "version": "1.2.3_20261221T093000Z",
//!     "publisher": "platform.engineering", "arch": "arm64", "os": "darwin",
//!     "summary": "", "description": "", "requirements": [], "metadata": {},
//!     "actions": [{"type": "Dir", "path": "bin", "owner": "root", "group": "admin", "mode": "0755"}]
//! }"#)?;
//! assert_eq!(Manifest::from_json(manifest.to_json().as_bytes())?, manifest);
//! # Ok::<(), orbital::Error>(())
//! ```

mod action;
#[cfg(feature = "archive")]
pub mod archive;
#[cfg(feature = "archive")]
pub mod build;
#[cfg(feature = "engine")]
pub mod engine;
mod error;
mod header;
mod json;
mod manifest;
mod name;
#[cfg(feature = "pkl")]
pub mod opkgfile;
mod platform;
#[cfg(feature = "repository")]
pub mod repository;
mod requirement;
#[cfg(feature = "pkl")]
mod schema;
#[cfg(feature = "solve")]
pub mod solve;
#[cfg(feature = "tree")]
pub mod tree;
mod version;

pub use action::{Action, Dir, File, Mode, Owner, Signature, SymLink, Target, Template, TreePath};
pub use error::{Error, Reason, Result, hint_of};
pub use header::{Header, Metadata};
pub use manifest::Manifest;
pub use name::{Id, Name, PackageName, Reference};
pub use platform::{Arch, Os, Platform};
pub use requirement::{Method, Operator, Request, Requirement};
pub use version::{BuildTime, Version};

/// The format version of headers and manifests that this implementation reads
/// and writes: their `v` field.
pub const FORMAT_VERSION: u64 = 1;

/// Whether text has a control character: one below U+0020, or from U+007F to
/// U+009F. Nothing that is shown to a person may have one, so that a package
/// cannot write to the terminal of whoever lists it.
pub(crate) fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

/// The types of opki that the model is written in: the publisher is a
/// [`Domain`](opki::Domain), a file's digest a [`Digest`](opki::Digest), and a
/// signature a pair of [`Envelope`](opki::Envelope)s.
pub use opki;

/// The stores that repositories are kept in: a directory, memory, HTTPS, S3,
/// Google Cloud Storage and Azure Blob Storage.
#[cfg(feature = "repository")]
pub use ostore;
