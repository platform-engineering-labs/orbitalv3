//! Reversing a transaction: putting back the packages it changed, as they
//! were before it, where they are still as it left them.

use super::{
    id::TransactionId,
    state::{Change, Operation, State, Status},
};
use crate::{Error, Id, Method, Operator, PackageName, Requirement, Result, Version, solve::Job};
use std::collections::BTreeMap;

/// What reverses a transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reversal {
    /// What is asked for: for each name the transaction changed, the build
    /// there was before it, or that the name not be installed.
    pub jobs: Vec<Job>,
    /// The operations that do it: what installs, in the order of the names,
    /// and then what removes. A package that is put back is as it was, asked
    /// for and frozen.
    pub operations: Vec<Operation>,
}

/// What a transaction did to one name.
#[derive(Default)]
struct Did<'a> {
    /// The operation that removes what was installed before it.
    before: Option<&'a Operation>,
    /// The version it left, or none: `None` if it did nothing to the name.
    after: Option<Option<Version>>,
}

impl State {
    /// The last transaction after `id` that did something to `name`.
    fn changed_since(
        &self,
        id: &TransactionId,
        name: &PackageName,
    ) -> Result<Option<TransactionId>> {
        let all = self.transactions()?;
        for (later, _) in all.iter().rev() {
            if later == id {
                break;
            }
            let Some(transaction) = self.transaction(later)? else {
                continue;
            };
            let did = |operation: &Operation| operation.done && operation.package.name == *name;
            if transaction.operations.iter().any(did) {
                return Ok(Some(*later));
            }
        }
        Ok(None)
    }

    /// What reverses the transaction `id`: for each name it changed, what
    /// puts back the build there was before it, or takes the name out.
    ///
    /// Only what its operations that are done did is reversed, so one that
    /// was abandoned is reversed as far as it went. A transaction is reversed
    /// only while every package it changed is as it left it.
    ///
    /// Whether the tree's other packages allow it is not looked at here: see
    /// [`Tree::reverse`](super::Tree::reverse).
    ///
    /// # Errors
    ///
    /// - [`Error::NoSuchTransaction`].
    /// - [`Error::InvalidTransaction`] if it is open.
    /// - [`Error::NotReversible`] if it changed nothing, or a package it
    ///   changed was changed since, with the transaction that did.
    pub fn reversal(&self, id: &TransactionId) -> Result<Reversal> {
        let transaction = self
            .transaction(id)?
            .ok_or_else(|| Error::NoSuchTransaction(id.to_string()))?;
        if transaction.status == Status::Open {
            return Err(Error::InvalidTransaction(
                id.to_string(),
                "it is open, and is finished or abandoned before it is reversed".to_string(),
            ));
        }
        let mut names: BTreeMap<&PackageName, Did<'_>> = BTreeMap::new();
        for operation in &transaction.operations {
            let did = names.entry(&operation.package.name).or_default();
            if operation.change == Change::Remove {
                did.before = Some(operation);
            }
            if !operation.done {
                continue;
            }
            let version = &operation.package.version;
            match operation.change {
                Change::Install => did.after = Some(Some(version.clone())),
                // where one before it installed another version, that one
                // took its place already and stays
                Change::Remove => match &did.after {
                    Some(Some(other)) if other != version => {}
                    _ => did.after = Some(None),
                },
            }
        }
        let mut jobs = Vec::new();
        let mut installs = Vec::new();
        let mut removes = Vec::new();
        for (name, did) in names {
            let Some(after) = did.after else { continue };
            let before = did.before.map(|operation| &operation.package.version);
            if before == after.as_ref() {
                continue;
            }
            let now = self
                .get(name)?
                .map(|held| held.manifest.header().version.clone());
            if now != after {
                let by = match self.changed_since(id, name)? {
                    Some(later) => format!(" by the transaction {later}, which is reversed first"),
                    None => String::new(),
                };
                return Err(Error::NotReversible(
                    id.to_string(),
                    format!("{name} was changed since{by}"),
                ));
            }
            match did.before {
                Some(removed) => {
                    jobs.push(Job::Install(Requirement::new(
                        name.clone(),
                        Method::Depends,
                        Operator::Exq,
                        removed.package.version.clone(),
                    )?));
                    installs.push(Operation {
                        change: Change::Install,
                        done: false,
                        ..removed.clone()
                    });
                }
                None => jobs.push(Job::Remove {
                    name: name.clone(),
                    dependents: crate::solve::Dependents::Keep,
                }),
            }
            if let Some(version) = after {
                removes.push(Operation::remove(Id::new(name.clone(), version)?));
            }
        }
        if jobs.is_empty() {
            return Err(Error::NotReversible(
                id.to_string(),
                "it changed nothing".to_string(),
            ));
        }
        installs.extend(removes);
        Ok(Reversal {
            jobs,
            operations: installs,
        })
    }
}
