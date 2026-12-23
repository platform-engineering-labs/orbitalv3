//! Changing a tree's packages: a transaction is begun, and then done one
//! operation at a time, each written to the tree and then recorded.

use super::{
    files::{Contents, MachineOwners, Owners, check_files, install_files, remove_files},
    id::TransactionId,
    open::{Access, Tree},
    registry::DATA_DIR,
    state::{Change, Operation, State, Status},
};
use crate::{
    Action, Error, Id, Manifest, Result,
    solve::{Job, Policy},
};
use std::collections::BTreeSet;

/// Where the packages a transaction installs come from.
pub trait Packages {
    /// The manifest of the package `id`, and the contents of its files.
    ///
    /// What is given is taken as it is: whether a package is the
    /// publisher's is looked at where it is fetched, before it is here.
    fn package(&mut self, id: &Id) -> Result<(Manifest, Box<dyn Contents + '_>)>;
}

/// The manifest of the package an operation installs, from `packages`.
fn manifest_of(
    packages: &mut dyn Packages,
    transaction: &TransactionId,
    id: &Id,
) -> Result<Manifest> {
    let (manifest, _) = packages.package(id)?;
    check(&manifest, transaction, id)?;
    Ok(manifest)
}

fn check(manifest: &Manifest, transaction: &TransactionId, id: &Id) -> Result<()> {
    if manifest.header().id().ok().as_ref() != Some(id) {
        return Err(Error::InvalidTransaction(
            transaction.to_string(),
            format!("what was given for {id} is another package"),
        ));
    }
    Ok(())
}

/// The paths a package has, and the directories it has them in.
fn paths(manifest: &Manifest) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    for path in manifest.contents().filter_map(Action::path) {
        paths.extend(path.ancestors().map(str::to_string));
        paths.insert(path.as_str().to_string());
    }
    paths
}

impl Tree {
    /// The tree's database, opened as the tree is.
    pub fn state(&self) -> Result<State> {
        State::open(&self.state_path(), self.access())
    }

    fn writable(&self) -> Result<()> {
        match self.access() {
            Access::Writable => Ok(()),
            Access::ReadOnly => Err(Error::ReadOnly(self.root().display().to_string())),
        }
    }

    /// Who the users and groups a package names are: the machine's, in a
    /// tree that root owns, and nobody's in any other, where they are not
    /// applied.
    fn owners(&self) -> Result<Option<MachineOwners>> {
        Ok(self.is_privileged()?.then_some(MachineOwners))
    }

    /// Begin a transaction on the tree: look for what would stop it, and if
    /// nothing would, record it with every operation not done. Nothing is
    /// written to the tree but that record. [`Tree::resume`] does the
    /// operations.
    ///
    /// # Errors
    ///
    /// Before anything is recorded:
    ///
    /// - [`Error::ReadOnly`] if the tree was opened to read.
    /// - What [`State::begin`] gives.
    /// - What `packages` gives for a package it does not have, and
    ///   [`Error::InvalidTransaction`] if it gives another package.
    /// - [`Error::Clash`] where two packages would have one path.
    /// - [`Error::InTheWay`] and [`Error::NoSuchOwner`]: see
    ///   [`check_files`]. A path in the tree's own directory, `.ops`, is in
    ///   the way too.
    pub fn begin(
        &mut self,
        id: &TransactionId,
        jobs: &[Job],
        policy: Policy,
        reverses: Option<&TransactionId>,
        operations: &[Operation],
        packages: &mut dyn Packages,
    ) -> Result<()> {
        self.writable()?;
        let mut state = self.state()?;
        if let Some(open) = state.unfinished()? {
            return Err(Error::UnfinishedTransaction(open.to_string()));
        }
        let mut incoming = Vec::new();
        let mut leaving = Vec::new();
        for operation in operations {
            match operation.change {
                Change::Install => incoming.push(manifest_of(packages, id, &operation.package)?),
                Change::Remove => leaving.push(operation.package.name.clone()),
            }
        }
        let clashes = state.clashes(&incoming.iter().collect::<Vec<_>>(), &leaving)?;
        if !clashes.is_empty() {
            let listed: Vec<String> = clashes.iter().map(ToString::to_string).collect();
            return Err(Error::Clash(listed.join("; ")));
        }
        let owners = self.owners()?;
        let owners = owners.as_ref().map(|owners| owners as &dyn Owners);
        for manifest in &incoming {
            for path in manifest.contents().filter_map(Action::path) {
                let top = path.as_str().split('/').next().unwrap_or_default();
                if top == DATA_DIR {
                    return Err(Error::InTheWay(format!(
                        "{path}: {DATA_DIR} is the tree's own, and no package's"
                    )));
                }
            }
            check_files(self.root(), manifest, owners)?;
        }
        state.begin(id, jobs, policy, reverses, operations)
    }

    /// Do the operations of the open transaction `id` that are not done, in
    /// order, and close it. This is how a transaction is done, and how one
    /// that did not finish is taken up again.
    ///
    /// An operation that installs puts the package's files in the tree and
    /// then records it. Where another version of the package is installed,
    /// what only that one had is taken out once the new one's files are in.
    /// An operation that removes takes the package's files out, apart from
    /// what a package that stays has, and then takes it out of what is
    /// installed.
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`], [`Error::NoSuchTransaction`], and
    /// [`Error::InvalidTransaction`] if it is not open. After that, the
    /// error of the operation that failed: what was done before it is done
    /// and recorded, what that operation wrote stays, and the transaction
    /// stays open.
    pub fn resume(&mut self, id: &TransactionId, packages: &mut dyn Packages) -> Result<()> {
        self.writable()?;
        let mut state = self.state()?;
        let transaction = state
            .transaction(id)?
            .ok_or_else(|| Error::NoSuchTransaction(id.to_string()))?;
        // said before anything is written
        if transaction.status != Status::Open {
            return Err(Error::InvalidTransaction(
                id.to_string(),
                format!("it is {}, and not open", transaction.status.as_str()),
            ));
        }
        let owners = self.owners()?;
        let owners = owners.as_ref().map(|owners| owners as &dyn Owners);
        for (index, operation) in transaction.operations.iter().enumerate() {
            if operation.done {
                continue;
            }
            let name = &operation.package.name;
            let apart = [name.clone()];
            let installed = state.get(name)?;
            match operation.change {
                Change::Install => {
                    let (manifest, mut contents) = packages.package(&operation.package)?;
                    check(&manifest, id, &operation.package)?;
                    install_files(self.root(), &manifest, contents.as_mut(), owners)?;
                    drop(contents);
                    if let Some(old) = installed.filter(|old| old.manifest != manifest) {
                        let stays = paths(&manifest);
                        remove_files(self.root(), &old.manifest, &mut |path| {
                            Ok(stays.contains(path) || state.needs(path, &apart)?)
                        })?;
                    }
                    state.complete(id, index, Some(&manifest))?;
                }
                Change::Remove => {
                    let held = installed
                        .filter(|held| held.manifest.header().version == operation.package.version);
                    if let Some(held) = held {
                        remove_files(self.root(), &held.manifest, &mut |path| {
                            state.needs(path, &apart)
                        })?;
                    }
                    state.complete(id, index, None)?;
                }
            }
        }
        state.finish(id)
    }

    /// Close the open transaction `id` as it stands. The tree is left as it
    /// is: what was done stays done, and what an operation that failed
    /// wrote stays where it is.
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`], and what [`State::abandon`] gives.
    pub fn abandon(&mut self, id: &TransactionId) -> Result<()> {
        self.writable()?;
        self.state()?.abandon(id)
    }
}
