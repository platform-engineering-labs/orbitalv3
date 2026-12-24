//! Changing a tree's packages: a change is proposed, and then applied.

use super::{
    files::Brought,
    obtain::{Archives, obtain, obtain_with},
    releases::PackageChange,
};
use crate::{
    Error, Header, Id, Method, PackageName, Requirement, Result,
    archive::Archive,
    repository::Metadata,
    solve::{Dependents, Installed, Job, Options, Policy, Pool, meets, solve},
    tree::{Change, Operation, Remote, Status, TransactionId, Tree, TrustEntry},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::PathBuf,
};
use time::OffsetDateTime;

/// A package a proposal installs that is not in the tree's cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetch {
    pub id: Id,
    /// The size of its archive, in bytes.
    pub size: u64,
}

/// A package that is installed and stays, and is recorded anew as asked
/// for or as not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marked {
    pub name: PackageName,
    /// Whether it is recorded as asked for from here on.
    pub requested: bool,
}

/// A change that is proposed: what was asked for, and what would be done.
/// It is in no database and has no id; applying it makes a transaction.
///
/// It is made by proposing, and read: nothing else makes one, so what is
/// applied is what was proposed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub(crate) jobs: Vec<Job>,
    pub(crate) policy: Policy,
    pub(crate) reverses: Option<TransactionId>,
    pub(crate) operations: Vec<Operation>,
    pub(crate) fetch: Vec<Fetch>,
    /// Where the proposal is of everything a tree is to have, as one made
    /// from a Treefile is: the names that are asked for. Once it is
    /// applied, a package that is installed is recorded as asked for when
    /// its name is one of these, and as not when it is not.
    pub(crate) asked: Option<BTreeSet<PackageName>>,
    pub(crate) marks: Vec<Marked>,
    /// The packages it installs that were given as files, and where the
    /// archive of each is. They are not fetched.
    pub(crate) files: BTreeMap<Id, PathBuf>,
}

impl Proposal {
    /// What was asked for, as jobs.
    pub fn jobs(&self) -> &[Job] {
        &self.jobs
    }

    /// Which candidate of a name was best.
    pub fn policy(&self) -> Policy {
        self.policy
    }

    /// The transaction it reverses, if it reverses one.
    pub fn reverses(&self) -> Option<&TransactionId> {
        self.reverses.as_ref()
    }

    /// What would be done to packages, in order.
    pub fn operations(&self) -> &[Operation] {
        &self.operations
    }

    /// What would be done to each package, in the order of the names: the
    /// operations, with the removing of one build of a name and the
    /// installing of another taken together as one change of that name.
    pub fn changes(&self) -> Vec<PackageChange> {
        PackageChange::of(&self.operations)
    }

    /// The packages that would be fetched, in the order they are installed.
    pub fn fetch(&self) -> &[Fetch] {
        &self.fetch
    }

    /// The packages that are installed and stay, and would be recorded
    /// anew as asked for or as not, in the order of their names. Only a
    /// proposal of everything a tree is to have, as one made from a
    /// Treefile is, has any.
    pub fn marks(&self) -> &[Marked] {
        &self.marks
    }

    /// Whether no package would be installed or removed. Such a proposal
    /// may still change which packages are recorded as asked for: see
    /// [`Proposal::is_noop`].
    pub fn is_empty(&self) -> bool {
        self.operations.is_empty()
    }

    /// Whether applying it would change nothing at all: no package would
    /// be installed or removed, and none recorded anew.
    pub fn is_noop(&self) -> bool {
        self.operations.is_empty() && self.marks.is_empty()
    }
}

/// What applying a proposal did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    /// The transaction that was made, or none where no package was
    /// installed or removed.
    pub transaction: Option<TransactionId>,
    /// The packages that are installed and stayed, and were recorded anew
    /// as asked for or as not, in the order of their names.
    pub marked: Vec<Marked>,
    /// What the transaction did, in order.
    operations: Vec<Operation>,
}

impl Applied {
    /// What was done to each package, in the order of the names: the
    /// operations of the transaction that was made, folded as
    /// [`Proposal::changes`] folds them. Where no transaction was made
    /// there are none.
    pub fn changes(&self) -> Vec<PackageChange> {
        PackageChange::of(&self.operations)
    }

    /// Whether nothing at all was changed.
    pub fn is_noop(&self) -> bool {
        self.transaction.is_none() && self.marked.is_empty()
    }
}

/// The copies of metadata the tree has of a repository, in the order of the
/// platforms the tree takes.
fn copies(tree: &Tree, entry: &TrustEntry) -> Result<Vec<Metadata>> {
    let repository = entry.repository();
    let mut copies = Vec::new();
    for platform in tree.config().platform.accepts() {
        let kept = tree.metadata_path(&repository, platform);
        if kept.is_file() {
            copies.push(Metadata::open_read_only(&kept)?);
        }
    }
    Ok(copies)
}

/// The trust list entries that are used, in the order they come.
fn used(tree: &Tree) -> Result<Vec<TrustEntry>> {
    let mut entries = tree.state()?.repositories()?;
    entries.retain(|entry| entry.enabled);
    Ok(entries)
}

/// The packages there are for the tree to install: those that the copies of
/// metadata it has list, of the repositories of its trust list that are
/// used, in the channels it takes from each: see [`Tree::channels_of`]. A
/// repository's place in the trust list is the priority of its packages.
///
/// Nothing is refreshed: the pool is of what the last refresh brought.
pub fn pool(tree: &Tree) -> Result<Pool> {
    let mut pool = Pool::new(tree.config().platform)?;
    for (place, entry) in used(tree)?.iter().enumerate() {
        let channels: Vec<_> = tree.channels_of(entry).iter().cloned().collect();
        for metadata in copies(tree, entry)? {
            for listed in metadata.entries(&channels)? {
                pool.add(listed.header, place as u32)?;
            }
        }
    }
    Ok(pool)
}

/// What a tree has to choose from, read once: the packages there are to
/// install, and the packages that are installed. A change that names
/// several packages resolves each name and is solved against the one
/// catalog, and reads the tree's metadata once for all of it.
#[derive(Clone, Debug)]
pub struct Catalog {
    pub(crate) pool: Pool,
    pub(crate) installed: Vec<Installed>,
}

impl Catalog {
    /// Read what the tree has to choose from. Nothing is refreshed.
    pub fn of(tree: &Tree) -> Result<Catalog> {
        Ok(Catalog {
            pool: pool(tree)?,
            installed: tree.state()?.installed()?,
        })
    }

    /// The packages there are to install.
    pub fn pool(&self) -> &Pool {
        &self.pool
    }

    /// The packages that are installed.
    pub fn installed(&self) -> &[Installed] {
        &self.installed
    }

    /// Put the packages that were given as files ahead of every
    /// repository's.
    fn with(mut self, brought: &[Brought]) -> Result<Catalog> {
        for given in brought {
            if !self.pool.prefer(given.header.clone())? {
                return Err(Error::InvalidPlatform(
                    given.header.platform().to_string(),
                    "the provided package does not run on the tree's platform",
                ));
            }
        }
        Ok(self)
    }
}

/// Where the archive of a package is in the tree's cache, if it is there.
fn cached(tree: &Tree, id: &Id) -> Option<PathBuf> {
    let dir = tree.archive_dir(&id.name.publisher);
    tree.config()
        .platform
        .accepts()
        .iter()
        .map(|platform| dir.join(id.archive_name(*platform)))
        .find(|path| path.is_file())
}

/// The header and the size of the archive of a package that a repository of
/// the trust list has.
fn listed(tree: &Tree, entries: &[TrustEntry], id: &Id) -> Result<Option<(Header, u64)>> {
    for entry in entries {
        if entry.address.publisher() != &id.name.publisher {
            continue;
        }
        let taken = tree.channels_of(entry);
        for metadata in copies(tree, entry)? {
            if let Some(found) = metadata.get(id)?
                && found.channels.iter().any(|held| taken.contains(held))
            {
                return Ok(Some((found.header, found.size)));
            }
        }
    }
    Ok(None)
}

/// What a proposal that installs `ids` would fetch.
fn to_fetch(tree: &Tree, entries: &[TrustEntry], ids: &[&Id]) -> Result<Vec<Fetch>> {
    let mut fetch = Vec::new();
    for id in ids {
        if cached(tree, id).is_some() {
            continue;
        }
        let (_, size) =
            listed(tree, entries, id)?.ok_or_else(|| Error::NoSuchPackage(id.to_string()))?;
        fetch.push(Fetch {
            id: (*id).clone(),
            size,
        });
    }
    Ok(fetch)
}

/// Put `headers` in order so that what a package needs comes before it, and
/// otherwise by name. Packages that need each other are by name.
fn needed_first(headers: Vec<&Header>) -> Vec<&Header> {
    let mut left: BTreeMap<PackageName, &Header> = headers
        .into_iter()
        .map(|header| (header.package_name(), header))
        .collect();
    let mut ordered: Vec<&Header> = Vec::new();
    while !left.is_empty() {
        let ready = left.iter().find(|(name, header)| {
            header.requirements.iter().all(|requirement| {
                requirement.method != crate::Method::Depends
                    || !left
                        .iter()
                        .any(|(other, candidate)| other != *name && meets(candidate, requirement))
            })
        });
        // one of a ring of packages that need each other: the first by name
        let name = match ready {
            Some((name, _)) => name.clone(),
            None => left
                .keys()
                .next()
                .cloned()
                .unwrap_or_else(|| unreachable!()),
        };
        if let Some(header) = left.remove(&name) {
            ordered.push(header);
        }
    }
    ordered
}

/// Propose a change: what would be installed and removed so that `jobs` are
/// done, in the order it would be done, and what would be fetched.
///
/// - **What there is to install** is [`pool`]: nothing is refreshed.
/// - **What is installed stays as it is unless a job says otherwise:** the
///   policy is [`Policy::Installed`].
/// - **The order.** What is installed comes first, each package after what
///   it needs, and then what is removed, each package before what it needs.
///   Otherwise they are by name.
/// - **Whether a package is recorded as asked for.** One that meets the
///   requirement of an `install` job is. One that takes the place of an
///   installed version is as that one was.
///
/// A proposal with nothing in it is not an error: there is nothing to do.
///
/// # Errors
///
/// What [`solve`] gives, and [`Error::NoSuchPackage`] for a package to
/// install that is neither in the cache nor in a repository's metadata.
pub fn propose(tree: &Tree, jobs: &[Job]) -> Result<Proposal> {
    propose_with(tree, jobs, &[])
}

/// [`propose`], with packages that were given as files.
///
/// - **Each joins what there is to install,** ahead of every repository's
///   packages, so that what it needs is found as for any package.
/// - **Each is asked for:** after `jobs` there is an `install` job for
///   that very build of each, in the order given.
/// - **None is fetched.** The proposal says where the archive of each is,
///   and applying it verifies each like any package and keeps it in the
///   tree's cache.
///
/// # Errors
///
/// As [`propose`], and [`Error::InvalidPlatform`] for a file whose package
/// does not run on what the tree is for.
pub fn propose_with(tree: &Tree, jobs: &[Job], brought: &[Brought]) -> Result<Proposal> {
    propose_from(tree, Catalog::of(tree)?, jobs, brought)
}

/// [`propose_with`], against a catalog that was read already: so that what
/// resolved the names of a change and what solves it read the tree once.
pub fn propose_from(
    tree: &Tree,
    catalog: Catalog,
    jobs: &[Job],
    brought: &[Brought],
) -> Result<Proposal> {
    let Catalog { pool, installed } = catalog.with(brought)?;
    let options = Options {
        policy: Policy::Installed,
        ..Options::default()
    };
    let mut jobs = jobs.to_vec();
    for given in brought {
        jobs.push(Job::Install(Requirement {
            name: given.id.name.clone(),
            method: Method::Depends,
            operator: crate::Operator::Exq,
            version: Some(given.id.version.clone()),
        }));
    }
    let solution = solve(&pool, &installed, &jobs, &options)?;
    proposal(tree, &pool, &installed, &solution, jobs, None, brought)
}

/// The packages a tree has once a solution is done: what is installed and
/// stays, and what comes.
fn afterwards<'a>(
    pool: &'a Pool,
    installed: &'a [Installed],
    solution: &crate::solve::Solution,
) -> Result<Vec<&'a Header>> {
    let leaving: BTreeSet<&Id> = solution.remove.iter().collect();
    let mut after = Vec::new();
    for package in installed {
        if !leaving.contains(&package.id()) {
            after.push(&package.header);
        }
    }
    for id in &solution.install {
        after.push(
            pool.get(id)
                .ok_or_else(|| Error::NoSuchPackage(id.to_string()))?,
        );
    }
    Ok(after)
}

/// Of `after`, the packages that are wanted: those that meet one of
/// `requirements`, and those that meet what a wanted package needs.
fn wanted<'a>(after: &[&'a Header], requirements: &[Requirement]) -> Vec<&'a Header> {
    let mut wanted: Vec<&Header> = Vec::new();
    let add = |wanted: &mut Vec<&'a Header>, requirement: &Requirement| {
        for header in after {
            if meets(header, requirement) && !wanted.iter().any(|held| std::ptr::eq(*held, *header))
            {
                wanted.push(header);
            }
        }
    };
    for requirement in requirements {
        add(&mut wanted, requirement);
    }
    let mut next = 0;
    while next < wanted.len() {
        let header = wanted[next];
        next += 1;
        for requirement in &header.requirements {
            if requirement.method == Method::Depends {
                add(&mut wanted, requirement);
            }
        }
    }
    wanted
}

/// Propose that the tree have exactly what `requirements` ask for: a
/// package that meets each, what those need, and nothing else. This is what
/// applying a Treefile proposes.
///
/// - **It is solved with only what is asked for to be there:** an `install`
///   job for each requirement, in order, and what is installed does not
///   stay because it is installed. So what is missing is installed, and
///   what is installed that nothing asked for needs is removed.
/// - **What is installed and needed stays as it is:** the policy is
///   [`Policy::Installed`], and nothing is updated.
/// - **A frozen package stays,** and has to be wanted: one that neither
///   meets a requirement nor meets what a wanted package needs is
///   [`Error::Frozen`]. It is thawed first, or listed.
/// - **The jobs of the proposal** are those `install` jobs, and then a
///   `remove` job for each name that goes, by name, so that the transaction
///   says what was done.
/// - **Whether a package is recorded as asked for** is whether it meets one
///   of the requirements, whatever it was before. That is so of what is
///   installed already too, once the proposal is applied.
///
/// # Errors
///
/// As [`propose`], and [`Error::Frozen`].
pub fn propose_exactly(tree: &Tree, requirements: &[Requirement]) -> Result<Proposal> {
    let pool = pool(tree)?;
    let installed = tree.state()?.installed()?;
    let options = Options {
        policy: Policy::Installed,
        exact: true,
        ..Options::default()
    };
    let mut jobs: Vec<Job> = requirements.iter().cloned().map(Job::Install).collect();
    let solution = solve(&pool, &installed, &jobs, &options)?;
    let after = afterwards(&pool, &installed, &solution)?;
    let wanted = wanted(&after, requirements);
    for package in &installed {
        if package.frozen
            && !wanted
                .iter()
                .any(|held| std::ptr::eq(*held, &package.header))
        {
            return Err(Error::Frozen(package.id().to_string()));
        }
    }
    let coming: BTreeSet<&PackageName> = solution.install.iter().map(|id| &id.name).collect();
    let going: BTreeSet<&PackageName> = solution
        .remove
        .iter()
        .map(|id| &id.name)
        .filter(|name| !coming.contains(name))
        .collect();
    jobs.extend(going.into_iter().cloned().map(|name| Job::Remove {
        name,
        dependents: Dependents::Keep,
    }));
    proposal(
        tree,
        &pool,
        &installed,
        &solution,
        jobs,
        Some(requirements),
        &[],
    )
}

/// The proposal of a solution. With `exactly`, it is of everything the tree
/// is to have, and a package is asked for when it meets one of them.
fn proposal(
    tree: &Tree,
    pool: &Pool,
    installed: &[Installed],
    solution: &crate::solve::Solution,
    jobs: Vec<Job>,
    exactly: Option<&[Requirement]>,
    brought: &[Brought],
) -> Result<Proposal> {
    let policy = Policy::Installed;
    let held: BTreeMap<PackageName, &Installed> = installed
        .iter()
        .map(|package| (package.header.package_name(), package))
        .collect();
    let asked: Vec<_> = jobs
        .iter()
        .filter_map(|job| match job {
            Job::Install(requirement) => Some(requirement),
            _ => None,
        })
        .collect();
    let mut incoming = Vec::new();
    for id in &solution.install {
        let header = pool
            .get(id)
            .ok_or_else(|| Error::NoSuchPackage(id.to_string()))?;
        incoming.push(header);
    }
    let mut operations = Vec::new();
    let mut ids = Vec::new();
    for header in needed_first(incoming) {
        let id = header.id()?;
        let requested = match exactly {
            Some(requirements) => requirements
                .iter()
                .any(|requirement| meets(header, requirement)),
            None => {
                held.get(&id.name).is_some_and(|package| package.requested)
                    || asked.iter().any(|requirement| meets(header, requirement))
            }
        };
        operations.push(Operation::install(id, requested));
    }
    let leaving: BTreeSet<&Id> = solution.remove.iter().collect();
    let mut outgoing = Vec::new();
    for package in installed {
        if leaving.contains(&package.id()) {
            outgoing.push(&package.header);
        }
    }
    for header in needed_first(outgoing).into_iter().rev() {
        operations.push(Operation::remove(header.id()?));
    }
    for operation in &operations {
        if operation.change == Change::Install {
            ids.push(&operation.package);
        }
    }
    // one that was given as a file is not fetched
    let files: BTreeMap<Id, PathBuf> = brought
        .iter()
        .filter(|given| ids.contains(&&given.id))
        .map(|given| (given.id.clone(), given.path.clone()))
        .collect();
    ids.retain(|id| !files.contains_key(*id));
    let fetch = to_fetch(tree, &used(tree)?, &ids)?;
    let asked: Option<BTreeSet<PackageName>> = match exactly {
        Some(requirements) => Some(
            afterwards(pool, installed, solution)?
                .into_iter()
                .filter(|header| {
                    requirements
                        .iter()
                        .any(|requirement| meets(header, requirement))
                })
                .map(Header::package_name)
                .collect(),
        ),
        None => None,
    };
    // what is installed and stays, and would be recorded anew
    let mut marks = Vec::new();
    if let Some(asked) = &asked {
        let touched: BTreeSet<&PackageName> = operations
            .iter()
            .map(|operation| &operation.package.name)
            .collect();
        for package in installed {
            let name = package.header.package_name();
            let requested = asked.contains(&name);
            if !touched.contains(&name) && package.requested != requested {
                marks.push(Marked { name, requested });
            }
        }
        marks.sort_by(|one, other| one.name.cmp(&other.name));
    }
    Ok(Proposal {
        jobs,
        policy,
        reverses: None,
        fetch,
        operations,
        asked,
        marks,
        files,
    })
}

/// Propose reversing the transaction `id`: see
/// [`State::reversal`](crate::tree::State::reversal). Whether the packages
/// that stay allow it is looked at here, with the headers of what is put
/// back, from the cache or from a repository's metadata.
///
/// # Errors
///
/// What [`State::reversal`](crate::tree::State::reversal) gives;
/// [`Error::NoSuchPackage`] for a package to put back that is neither in the
/// cache nor in a repository's metadata; and [`Error::Frozen`],
/// [`Error::Unsolvable`] and [`Error::NotReversible`] where the packages
/// that are installed do not allow it.
pub fn propose_reversal(tree: &Tree, id: &TransactionId) -> Result<Proposal> {
    let state = tree.state()?;
    let reversal = state.reversal(id)?;
    let entries = used(tree)?;
    let mut headers = Vec::new();
    let mut ids = Vec::new();
    for operation in &reversal.operations {
        if operation.change != Change::Install {
            continue;
        }
        let package = &operation.package;
        // What is in the cache is taken only if it opens and is the
        // package: one that is spoilt is passed over for what a repository
        // lists, as getting a package passes it over.
        let kept = cached(tree, package).and_then(|path| {
            let manifest = Archive::open(File::open(&path).ok()?)
                .ok()?
                .manifest()
                .clone();
            (manifest.id() == *package).then(|| manifest.header().clone())
        });
        let header = match kept {
            Some(header) => header,
            None => {
                listed(tree, &entries, package)?
                    .ok_or_else(|| Error::NoSuchPackage(package.to_string()))?
                    .0
            }
        };
        headers.push(header);
        ids.push(package);
    }
    tree.allows(&state, id, &reversal, headers)?;
    let fetch = to_fetch(tree, &entries, &ids)?;
    Ok(Proposal {
        jobs: reversal.jobs,
        policy: Policy::Installed,
        reverses: Some(*id),
        operations: reversal.operations,
        fetch,
        asked: None,
        marks: Vec::new(),
        files: BTreeMap::new(),
    })
}

/// The packages the operations install.
fn installs(operations: &[Operation]) -> Vec<Id> {
    operations
        .iter()
        .filter(|operation| operation.change == Change::Install && !operation.done)
        .map(|operation| operation.package.clone())
        .collect()
}

/// Record each installed package that `of` takes as asked for, or as not:
/// as whether `asked` has its name. What was changed is added to `marked`.
fn mark(
    tree: &Tree,
    asked: &BTreeSet<PackageName>,
    marked: &mut Vec<Marked>,
    of: impl Fn(&PackageName) -> bool,
) -> Result<()> {
    let mut state = tree.state()?;
    for package in state.installed()? {
        let name = package.header.package_name();
        let requested = asked.contains(&name);
        if of(&name) && package.requested != requested {
            state.set_requested(&name, requested)?;
            marked.push(Marked { name, requested });
        }
    }
    Ok(())
}

/// Apply a proposal: get the packages it installs, each verified, and then
/// begin a transaction and do it. What was done is returned: the
/// transaction, or none for a proposal that installs and removes nothing,
/// and the packages that were recorded anew as asked for or as not.
///
/// A proposal that says the names that are asked for has what is installed
/// recorded so once the transaction is done, and where it has nothing to
/// install or remove, that is all that is done.
///
/// Nothing is recorded and nothing is written to the tree until every
/// package is got. What the tree has become since the proposal was made is
/// looked at when the transaction begins, which refuses what no longer
/// holds.
///
/// # Errors
///
/// What [`obtain`] gives, and then what [`Tree::begin`] gives, before
/// anything is recorded. After that what [`Tree::resume`] gives, with the
/// transaction left open: it is taken up again with [`retry`], or closed
/// with [`Tree::abandon`]. The id of the open transaction is what
/// [`State::unfinished`](crate::tree::State::unfinished) gives.
pub fn apply(
    tree: &mut Tree,
    remote: &dyn Remote,
    proposal: &Proposal,
    now: OffsetDateTime,
) -> Result<Applied> {
    tree.writable()?;
    let mut applied = Applied {
        transaction: None,
        marked: Vec::new(),
        operations: Vec::new(),
    };
    if proposal.is_empty() && proposal.asked.is_none() {
        return Ok(applied);
    }
    if let Some(open) = tree.state()?.unfinished()? {
        return Err(Error::UnfinishedTransaction(open.to_string()));
    }
    if !proposal.is_empty() {
        let ids = installs(&proposal.operations);
        let got = obtain_with(tree, remote, &ids, &proposal.files, now)?;
        let mut archives = Archives::new(&got);
        let id = TransactionId::now();
        // What stays is recorded as asked for or as not before the
        // transaction is begun, since nothing of the kind is recorded while
        // one is open: one that stops partway and is finished later has this
        // behind it already. If it is not begun, it is put back.
        if let Some(asked) = &proposal.asked {
            let leaving: BTreeSet<&PackageName> = proposal
                .operations
                .iter()
                .filter(|operation| operation.change == Change::Remove)
                .map(|operation| &operation.package.name)
                .collect();
            mark(tree, asked, &mut applied.marked, |name| {
                !leaving.contains(name)
            })?;
        }
        let begun = match &proposal.reverses {
            // What reverses a transaction is worked out again here, where
            // the tree is held to be changed: it may not be what was
            // proposed any more, and is then not done.
            Some(reversed) => tree.reverse(&id, reversed, &mut archives),
            None => tree.begin(
                &id,
                &proposal.jobs,
                proposal.policy,
                None,
                &proposal.operations,
                &mut archives,
            ),
        };
        if let Err(error) = begun {
            let mut state = tree.state()?;
            for was in applied.marked.drain(..) {
                state.set_requested(&was.name, !was.requested)?;
            }
            return Err(error);
        }
        applied.transaction = Some(id);
        tree.resume(&id, &mut archives)?;
        // what was done is what the transaction says, which for one that
        // reverses another was worked out again when it began
        if let Some(done) = tree.state()?.transaction(&id)? {
            applied.operations = done.operations;
        }
    }
    if let Some(asked) = &proposal.asked {
        mark(tree, asked, &mut applied.marked, |_| true)?;
        applied
            .marked
            .sort_by(|one, other| one.name.cmp(&other.name));
    }
    Ok(applied)
}

/// Take up the open transaction `id` again: get the packages that its
/// operations that are not done install, and do them.
///
/// # Errors
///
/// [`Error::NoSuchTransaction`], [`Error::InvalidTransaction`] if it is not
/// open, and what [`obtain`] and [`Tree::resume`] give.
pub fn retry(
    tree: &mut Tree,
    remote: &dyn Remote,
    id: &TransactionId,
    now: OffsetDateTime,
) -> Result<()> {
    tree.writable()?;
    let transaction = tree
        .state()?
        .transaction(id)?
        .ok_or_else(|| Error::NoSuchTransaction(id.to_string()))?;
    if transaction.status != Status::Open {
        return Err(Error::InvalidTransaction(
            id.to_string(),
            format!(
                "it is already {} and cannot be retried",
                transaction.status.as_str()
            ),
        ));
    }
    let got = obtain(tree, remote, &installs(&transaction.operations), now)?;
    tree.resume(id, &mut Archives::new(&got))
}
