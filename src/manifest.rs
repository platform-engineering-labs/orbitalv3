//! A package described in full: its header and everything it contains.

use crate::TreePath;
use crate::{
    Action, Error, Header, Result, Signature, Template,
    json::{self, Fields, ObjectWriter, write_array},
};
use opki::{Digest, DomainTrust, SigningKey, Verified, VerifyPolicy};
use std::collections::HashSet;
use time::OffsetDateTime;

/// A header and the actions that make up the package.
///
/// A manifest always keeps its rules: the paths are unique and nest only under
/// directories, a template is a file of the package and has a name no other
/// has, there is one signature per key, and the actions are in their one
/// order. So it can always be written, and what is written is what is
/// signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    header: Header,
    /// The directories, files, symlinks and templates by path, then the
    /// signatures by key id.
    actions: Vec<Action>,
}

impl Manifest {
    /// The platform it is for.
    pub fn platform(&self) -> crate::Platform {
        self.header.platform()
    }

    /// The id of the build this is the manifest of. A manifest is made of a
    /// header that has one.
    pub fn id(&self) -> crate::Id {
        self.header
            .id()
            .expect("a manifest is made of a header with a build time")
    }

    /// A manifest from a header and actions in any order.
    ///
    /// # Errors
    ///
    /// If the header is not valid, or the actions together break the rules.
    pub fn new(mut header: Header, actions: Vec<Action>) -> Result<Manifest> {
        // said here, so that a manifest's id is there to be read
        header.id()?;
        header.validate()?;
        header.requirements.sort();

        let (mut contents, mut signatures): (Vec<Action>, Vec<Action>) = actions
            .into_iter()
            .partition(|action| action.path().is_some());

        contents.sort_by(|a, b| a.path().cmp(&b.path()));
        if let Some(pair) = contents
            .windows(2)
            .find(|pair| pair[0].path() == pair[1].path())
        {
            return Err(Error::InvalidManifest(format!(
                "duplicate path {}: used by a {} and a {}",
                pair[0].path().expect("contents have paths"),
                pair[0].type_name(),
                pair[1].type_name(),
            )));
        }
        // anything a path passes through must be a directory, if it is listed at all
        let not_directories: HashSet<&str> = contents
            .iter()
            .filter(|action| !matches!(action, Action::Dir(_)))
            .filter_map(|action| action.path().map(|path| path.as_str()))
            .collect();
        for action in &contents {
            let path = action.path().expect("contents have paths");
            if let Some(parent) = path
                .ancestors()
                .find(|ancestor| not_directories.contains(ancestor))
            {
                return Err(Error::InvalidManifest(format!(
                    "{path} is inside {parent}, which is not a directory"
                )));
            }
        }

        // a template is a file of the package, and is known by its name
        let mut names = HashSet::new();
        for action in &contents {
            let Action::Template(template) = action else {
                continue;
            };
            Template::check_name(&template.name)?;
            let source = contents
                .binary_search_by(|action| action.path().cmp(&Some(&template.source)))
                .ok()
                .map(|index| &contents[index]);
            if !matches!(source, Some(Action::File(_))) {
                return Err(Error::InvalidManifest(format!(
                    "the template {} has the source {}, which is not a file of the package",
                    template.name, template.source,
                )));
            }
            if !names.insert(template.name.as_str()) {
                return Err(Error::InvalidManifest(format!(
                    "more than one template with the name {}",
                    template.name
                )));
            }
        }

        let key_id = |action: &Action| match action {
            Action::Signature(signature) => signature.key_id(),
            _ => unreachable!("only signatures have no path"),
        };
        signatures.sort_by_key(key_id);
        if let Some(pair) = signatures
            .windows(2)
            .find(|pair| key_id(&pair[0]) == key_id(&pair[1]))
        {
            return Err(Error::InvalidManifest(format!(
                "more than one signature by the key {}",
                key_id(&pair[0])
            )));
        }

        contents.append(&mut signatures);
        Ok(Manifest {
            header,
            actions: contents,
        })
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    /// Every action, in the order they are written.
    pub fn actions(&self) -> &[Action] {
        &self.actions
    }

    /// The directories, files, symlinks and templates, by path.
    pub fn contents(&self) -> impl Iterator<Item = &Action> {
        self.actions.iter().filter(|action| action.path().is_some())
    }

    /// The directory, file, symlink or template at `path`, if the package has
    /// one.
    ///
    /// Found without going through the others: the contents are kept by path.
    pub fn at(&self, path: &TreePath) -> Option<&Action> {
        // the contents come first, and the signatures after them
        let contents = self
            .actions
            .partition_point(|action| action.path().is_some());
        let contents = &self.actions[..contents];
        contents
            .binary_search_by(|action| action.path().cmp(&Some(path)))
            .ok()
            .map(|index| &contents[index])
    }

    /// The signatures, by key id.
    pub fn signatures(&self) -> impl Iterator<Item = &Signature> {
        self.actions.iter().filter_map(|action| match action {
            Action::Signature(signature) => Some(signature),
            _ => None,
        })
    }

    /// The header and actions back, to change and build a manifest from again.
    pub fn into_parts(self) -> (Header, Vec<Action>) {
        (self.header, self.actions)
    }

    /// The manifest as JSON, in its one form.
    pub fn to_json(&self) -> String {
        self.write(true)
    }

    /// What a signature over the manifest is made over: the manifest as JSON
    /// without its signatures.
    pub fn signing_json(&self) -> String {
        self.write(false)
    }

    /// The digest a manifest's signature is made over.
    pub fn digest(&self) -> Digest {
        Digest::of(self.signing_json().as_bytes())
    }

    fn header_digest(&self) -> Digest {
        self.header.digest().expect("a manifest's header is valid")
    }

    fn write(&self, with_signatures: bool) -> String {
        let mut out = String::new();
        let mut object = ObjectWriter::new(&mut out);
        self.header.write_fields(&mut object);
        write_array(
            object.field("actions"),
            self.actions
                .iter()
                .filter(|action| with_signatures || action.path().is_some()),
            |out, action| action.write(out),
        );
        object.end();
        out
    }

    /// Read a manifest from JSON.
    pub fn from_json(text: &[u8]) -> Result<Manifest> {
        let mut fields = Fields::new(json::parse(text)?, "a manifest")?;
        let header = Header::from_fields(&mut fields)?;
        let actions = fields
            .array("actions")?
            .into_iter()
            .map(Action::from_value)
            .collect::<Result<Vec<_>>>()?;
        fields.finish()?;
        Manifest::new(header, actions)
    }

    /// Sign the header and the manifest with `key`, dated `signed_at`.
    ///
    /// The signature is added to the manifest, replacing an earlier one by the
    /// same key. Nothing here checks that the key belongs to the publisher:
    /// that shows when the package is verified.
    pub fn sign(&mut self, key: &dyn SigningKey, signed_at: OffsetDateTime) -> Result<()> {
        let signature = Signature::new(
            opki::sign_digest(self.header_digest(), key, signed_at)?,
            opki::sign_digest(self.digest(), key, signed_at)?,
        )?;
        let key_id = signature.key_id();
        self.actions
            .retain(|action| !matches!(action, Action::Signature(old) if old.key_id() == key_id));
        let at = self
            .actions
            .iter()
            .position(
                |action| matches!(action, Action::Signature(other) if other.key_id() > key_id),
            )
            .unwrap_or(self.actions.len());
        self.actions.insert(at, Action::Signature(signature));
        Ok(())
    }

    /// Verify the package against its publisher's trust snapshot.
    ///
    /// A signature counts when both of its envelopes verify: the one over the
    /// manifest and the one over the header. The first that does makes the
    /// package verified. `trust` is the snapshot for the header's publisher.
    ///
    /// This shows that the publisher the header names made the package.
    /// Whether to accept that publisher is the caller's question.
    ///
    /// # Errors
    ///
    /// [`Error::NoSignature`] without signatures; [`Error::NoValidSignature`]
    /// when none verifies.
    pub fn verify(&self, trust: &DomainTrust, policy: &VerifyPolicy) -> Result<Verified> {
        let (manifest, header) = (self.digest(), self.header_digest());
        let publisher = &self.header.publisher;
        let mut failures = Vec::new();
        for signature in self.signatures() {
            let verified =
                opki::verify_digest(manifest, signature.manifest(), publisher, trust, policy)
                    .and_then(|verified| {
                        opki::verify_digest(header, signature.header(), publisher, trust, policy)
                            .map(|_| verified)
                    });
            match verified {
                Ok(verified) => return Ok(verified),
                Err(err) => failures.push(err),
            }
        }
        if failures.is_empty() {
            return Err(Error::NoSignature);
        }
        Err(Error::NoValidSignature(failures))
    }
}
