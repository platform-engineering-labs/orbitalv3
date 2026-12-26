//! Solving: which packages a tree is to hold.
//!
//! Given what is installed, what there is to install and what is asked for,
//! [`solve`] says what to install and what to remove. The search is osat's,
//! which gives one answer: the best in an order that the rules in `Design.md`
//! lay out, under Solving. Everything here follows those rules step by step,
//! so that the Go implementation gives the same answer.

use crate::{
    Error, Header, Id, Method, Operator, PackageName, Platform, Requirement, Result, Version,
    error::Reason,
};
use osat::{Limits, Lit, Outcome, Problem, Var};
use std::collections::{BTreeMap, BTreeSet};

/// How many decisions a search may make unless another limit is given.
pub const DEFAULT_MAX_DECISIONS: u64 = 100_000;

/// The packages there are to install, for one host.
#[derive(Clone, Debug)]
pub struct Pool {
    host: Platform,
    /// One header for an id, with its priority and the place of its platform
    /// among those the host takes.
    packages: BTreeMap<PackageName, BTreeMap<Version, (u32, usize, Header)>>,
}

impl Pool {
    /// An empty pool for `host`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidPlatform`] if `host` is not a machine's platform: one
    /// of its parts is `all`.
    pub fn new(host: Platform) -> Result<Pool> {
        if !host.is_host() {
            return Err(Error::InvalidPlatform(
                host.to_string(),
                "a host platform must name a specific operating system and architecture, not all",
            ));
        }
        Ok(Pool {
            host,
            packages: BTreeMap::new(),
        })
    }

    pub fn host(&self) -> Platform {
        self.host
    }

    /// Add a package, with the priority of the repository it is from: the
    /// place of that repository among the ones that are used, where 0 is the
    /// first. Returns whether it is now the one the pool has for its id.
    ///
    /// It is not when its platform does not run on the host. Nor is it when
    /// the pool already has a header for the id that comes before it: one of
    /// a repository that comes first, then one whose platform the host takes
    /// first, then the one that was added first.
    ///
    /// A package of a repository that comes first is preferred to a newer
    /// one of a repository that comes later, and the later one is installed
    /// only when the first cannot be.
    ///
    /// # Errors
    ///
    /// Whatever rule the header breaks.
    pub fn add(&mut self, header: Header, priority: u32) -> Result<bool> {
        header.validate()?;
        let platform = header.platform();
        let Some(place) = self
            .host
            .accepts()
            .iter()
            .position(|taken| *taken == platform)
        else {
            return Ok(false);
        };
        let versions = self.packages.entry(header.package_name()).or_default();
        match versions.get(&header.version) {
            Some((held, held_place, _)) if (*held, *held_place) <= (priority, place) => Ok(false),
            _ => {
                versions.insert(header.version.clone(), (priority, place, header));
                Ok(true)
            }
        }
    }

    /// Put a package ahead of every other of its id, whichever repository
    /// has one: a package that was given as a file. Returns whether it is
    /// now the one the pool has for its id, which it is unless its platform
    /// does not run on the host.
    ///
    /// # Errors
    ///
    /// Whatever rule the header breaks.
    pub fn prefer(&mut self, header: Header) -> Result<bool> {
        header.validate()?;
        let platform = header.platform();
        let Some(place) = self
            .host
            .accepts()
            .iter()
            .position(|taken| *taken == platform)
        else {
            return Ok(false);
        };
        let versions = self.packages.entry(header.package_name()).or_default();
        versions.insert(header.version.clone(), (0, place, header));
        Ok(true)
    }

    /// The priority the pool has for a package, and the last of all for one
    /// it does not have.
    fn priority(&self, name: &PackageName, version: &Version) -> u32 {
        self.packages
            .get(name)
            .and_then(|versions| versions.get(version))
            .map_or(u32::MAX, |(priority, _, _)| *priority)
    }

    /// The header the pool has for `id`.
    pub fn get(&self, id: &Id) -> Option<&Header> {
        let (_, _, header) = self.packages.get(&id.name)?.get(&id.version)?;
        Some(header)
    }

    /// The names the pool has packages of, in order.
    pub fn names(&self) -> impl Iterator<Item = &PackageName> {
        self.packages.keys()
    }

    /// The packages the pool has of a name, the best first as the policy
    /// [`Policy::Updated`] has it: one of a repository that comes first, and
    /// of those of one repository a newer version.
    pub fn candidates(&self, name: &PackageName) -> Vec<&Header> {
        let mut found: Vec<_> = match self.packages.get(name) {
            Some(versions) => versions.values().collect(),
            None => Vec::new(),
        };
        found.sort_by(|one, other| (one.0, &other.2.version).cmp(&(other.0, &one.2.version)));
        found.into_iter().map(|(_, _, header)| header).collect()
    }

    /// How many packages the pool has.
    pub fn len(&self) -> usize {
        self.packages.values().map(BTreeMap::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }
}

/// A package that is in the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// Its header, which keeps every rule a header has to.
    pub(crate) header: Header,
    /// A frozen package stays as it is.
    pub frozen: bool,
    /// Whether it was asked for, as opposed to brought in by something that
    /// needs it.
    pub requested: bool,
}

impl Installed {
    /// A package that is installed, by its header.
    ///
    /// # Errors
    ///
    /// Whatever rule the header breaks: an installed package is a build,
    /// and has an id.
    pub fn new(header: Header, frozen: bool, requested: bool) -> Result<Installed> {
        header.validate()?;
        header.id()?;
        Ok(Installed {
            header,
            frozen,
            requested,
        })
    }

    /// Its header.
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// Which build it is.
    pub fn id(&self) -> Id {
        self.header
            .id()
            .expect("an installed package is made of a header with a build time")
    }

    /// The platform it is for.
    pub fn platform(&self) -> Platform {
        self.header.platform()
    }
}

/// Whether removing a package takes what needs it too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dependents {
    /// What needs it stays, so a package that something needs is not
    /// removed: that has no solution.
    Keep,
    /// What needs it is removed with it.
    Remove,
}

/// One thing that is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    /// A package that meets the requirement, whose method is not looked at.
    Install(Requirement),
    /// That no version of the name be installed.
    Remove {
        name: PackageName,
        /// Whether what needs it is taken too.
        dependents: Dependents,
    },
    /// That an installed name be as new as it can.
    Update(PackageName),
    /// That every installed name be as new as it can.
    Upgrade,
}

/// Which candidate of a name is the best one, among those of the repository
/// that comes first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Policy {
    /// One of a repository that comes first is better, and of those a newer
    /// version.
    #[default]
    Updated,
    /// The installed version is best, and the rest are as for `Updated`.
    Installed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub policy: Policy,
    /// The most decisions the search may make. `None` is no limit.
    pub max_decisions: Option<u64>,
    /// That the tree have only what the jobs ask for and what that needs:
    /// what is installed does not stay because it is installed, and is
    /// removed unless something needs it. A frozen package stays.
    pub exact: bool,
}

impl Default for Options {
    /// The policy [`Policy::Updated`], [`DEFAULT_MAX_DECISIONS`], and what is
    /// installed stays.
    fn default() -> Options {
        Options {
            policy: Policy::Updated,
            max_decisions: Some(DEFAULT_MAX_DECISIONS),
            exact: false,
        }
    }
}

/// What to do to a tree: the packages to install and the packages to remove,
/// each in order. A newer version of a name in place of an older one is one
/// of each.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Solution {
    pub install: Vec<Id>,
    pub remove: Vec<Id>,
}

impl Solution {
    /// Whether there is nothing to do.
    pub fn is_empty(&self) -> bool {
        self.install.is_empty() && self.remove.is_empty()
    }
}

/// Whether the package `candidate` meets `requirement`: by its own name and
/// version, or by a name or a release that it provides.
pub fn meets(candidate: &Header, requirement: &Requirement) -> bool {
    if candidate.name == requirement.name.name
        && candidate.publisher == requirement.name.publisher
        && requirement.is_met_by(&candidate.version)
    {
        return true;
    }
    candidate.requirements.iter().any(|provided| {
        provided.method == Method::Provides
            && provided.name == requirement.name
            && match (&provided.operator, &provided.version) {
                (Operator::Any, _) => requirement.operator == Operator::Any,
                (Operator::Eq, Some(release)) => requirement.is_met_by(release),
                _ => false,
            }
    })
}

impl Policy {
    pub fn as_str(self) -> &'static str {
        match self {
            Policy::Updated => "updated",
            Policy::Installed => "installed",
        }
    }
}

impl std::fmt::Display for Policy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a job asks, in words, for what is said where it cannot be done.
fn said(job: &Job) -> String {
    match job {
        Job::Install(requirement) => match &requirement.version {
            Some(version) => format!(
                "{} {} {version} was requested for install",
                requirement.name, requirement.operator
            ),
            None => format!("{} was requested for install", requirement.name),
        },
        Job::Remove { name, .. } => format!("{name} was requested for removal"),
        Job::Update(name) => format!("{name} was requested for update"),
        Job::Upgrade => "an upgrade of all packages was requested".to_string(),
    }
}

/// What to install and what to remove, so that the jobs are done.
///
/// # Errors
///
/// - [`Error::NotInstalled`] and [`Error::Frozen`] for a job that cannot be
///   asked of what is installed.
/// - [`Error::Unsolvable`] when no set of packages does the jobs, with why.
/// - [`Error::TooHard`] when the search is stopped at its limit.
/// - [`Error::InvalidHeader`] when two installed packages have one name, and
///   whatever rule an installed header breaks.
/// - [`Error::InvalidRequirement`] for a job to install whose operator and
///   version do not go together.
pub fn solve(
    pool: &Pool,
    installed: &[Installed],
    jobs: &[Job],
    options: &Options,
) -> Result<Solution> {
    let mut held: BTreeMap<PackageName, &Installed> = BTreeMap::new();
    for package in installed {
        package.header.validate()?;
        let name = package.header.package_name();
        if held.insert(name.clone(), package).is_some() {
            return Err(Error::InvalidHeader(format!(
                "two installed packages have the same name {name}"
            )));
        }
    }
    for job in jobs {
        if let Job::Install(requirement) = job {
            // its method is not looked at, and the rest of it is
            Requirement {
                method: Method::Depends,
                ..requirement.clone()
            }
            .validate()?;
        }
    }
    let world = World::new(pool, &held);
    let removed = removals(&held, jobs)?;

    // --- the names that matter, and so the candidates ---
    let mut names: BTreeSet<PackageName> = held.keys().cloned().collect();
    let mut todo: Vec<PackageName> = names.iter().cloned().collect();
    let mut matter = |name: &PackageName, todo: &mut Vec<PackageName>| {
        if names.insert(name.clone()) {
            todo.push(name.clone());
        }
    };
    for job in jobs {
        match job {
            Job::Install(requirement) => {
                matter(&requirement.name, &mut todo);
                for (name, _) in world.meeting(requirement) {
                    matter(name, &mut todo);
                }
            }
            Job::Remove { name, .. } | Job::Update(name) => matter(name, &mut todo),
            Job::Upgrade => {}
        }
    }
    while let Some(name) = todo.pop() {
        for header in world.of(&name) {
            for requirement in depends(header) {
                matter(&requirement.name, &mut todo);
                for (meeting, _) in world.meeting(requirement) {
                    matter(meeting, &mut todo);
                }
            }
        }
    }

    // --- a variable for each candidate, in candidate order ---
    let mut problem = Problem::new();
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut vars: BTreeMap<(&PackageName, &Version), Var> = BTreeMap::new();
    for name in &names {
        for header in world.of(name) {
            let var = problem.new_var();
            vars.insert((name, &header.version), var);
            candidates.push(Candidate {
                id: Id {
                    name: name.clone(),
                    version: header.version.clone(),
                },
                header,
                var,
                priority: pool.priority(name, &header.version),
                installed: held
                    .get(name)
                    .is_some_and(|package| package.header.version == header.version),
            });
        }
    }
    // the candidates that meet a requirement, in candidate order
    let meeting = |requirement: &Requirement| -> Vec<Var> {
        world
            .meeting(requirement)
            .into_iter()
            .filter_map(|key| vars.get(&key).copied())
            .collect()
    };
    // where the candidates of each name are, since they are together
    let mut spans: BTreeMap<&PackageName, std::ops::Range<usize>> = BTreeMap::new();
    for (index, candidate) in candidates.iter().enumerate() {
        spans
            .entry(&candidate.id.name)
            .and_modify(|span| span.end = index + 1)
            .or_insert(index..index + 1);
    }
    let of_name = |name: &PackageName| -> Vec<&Candidate> {
        match spans.get(name) {
            Some(span) => candidates[span.clone()].iter().collect(),
            None => Vec::new(),
        }
    };

    // --- the clauses, each with its reason ---
    let mut reasons: Vec<Reason> = Vec::new();
    let mut clause = |problem: &mut Problem, literals: Vec<Lit>, reason: Reason| {
        problem.add_clause(literals);
        reasons.push(reason);
    };
    // 1. the jobs
    for (place, job) in jobs.iter().enumerate() {
        match job {
            Job::Install(requirement) => {
                let any = meeting(requirement).into_iter().map(Var::positive);
                clause(&mut problem, any.collect(), Reason::Job(place, said(job)));
            }
            Job::Remove { .. } => {
                for name in removed
                    .iter()
                    .filter(|(_, by)| **by == place)
                    .map(|(name, _)| name)
                {
                    for candidate in of_name(name) {
                        clause(
                            &mut problem,
                            vec![candidate.var.negative()],
                            Reason::Job(place, said(job)),
                        );
                    }
                }
            }
            Job::Update(_) | Job::Upgrade => {}
        }
    }
    // 2. what is frozen stays as it is
    for candidate in candidates.iter().filter(|candidate| candidate.installed) {
        if held[&candidate.id.name].frozen {
            clause(
                &mut problem,
                vec![candidate.var.positive()],
                Reason::Frozen(candidate.id.clone()),
            );
        }
    }
    // 3. what is installed stays, at some version, unless it is removed,
    // or only what is asked for is to be there
    let stays = held
        .keys()
        .filter(|name| !options.exact && !removed.contains_key(*name));
    for name in stays {
        let any = of_name(name)
            .into_iter()
            .map(|candidate| candidate.var.positive());
        clause(&mut problem, any.collect(), Reason::Installed(name.clone()));
    }
    // 4. what each candidate requires
    for candidate in &candidates {
        for requirement in &candidate.header.requirements {
            match requirement.method {
                Method::Depends => {
                    let mut literals = vec![candidate.var.negative()];
                    literals.extend(meeting(requirement).into_iter().map(Var::positive));
                    clause(
                        &mut problem,
                        literals,
                        Reason::Depends(candidate.id.clone(), requirement.clone()),
                    );
                }
                Method::Conflicts => {
                    for other in meeting(requirement) {
                        if other == candidate.var {
                            continue;
                        }
                        clause(
                            &mut problem,
                            vec![candidate.var.negative(), other.negative()],
                            Reason::Conflicts(
                                candidate.id.clone(),
                                candidates[other.index() as usize].id.clone(),
                            ),
                        );
                    }
                }
                Method::Provides => {}
            }
        }
    }
    // 5. one version of a name
    for name in &names {
        let versions = of_name(name);
        for (index, older) in versions.iter().enumerate() {
            for newer in &versions[index + 1..] {
                clause(
                    &mut problem,
                    vec![older.var.negative(), newer.var.negative()],
                    Reason::OneVersion(older.id.clone(), newer.id.clone()),
                );
            }
        }
    }

    // --- which answer is best: the names in rank order ---
    let upgrade = jobs.iter().any(|job| matches!(job, Job::Upgrade));
    let asked_for = || {
        held.iter()
            .filter(|(_, package)| package.requested)
            .map(|(name, _)| name)
    };
    let mut ranking = Ranking {
        names: &names,
        seen: BTreeSet::new(),
        ranked: Vec::new(),
    };
    let mut newest_first: BTreeSet<&PackageName> = BTreeSet::new();
    for job in jobs {
        match job {
            Job::Install(requirement) => ranking.requirement(&world, requirement),
            Job::Update(name) => {
                ranking.rank(name);
                newest_first.extend(names.get(name));
            }
            Job::Upgrade => {
                for name in asked_for() {
                    ranking.rank(name);
                }
            }
            Job::Remove { .. } => {}
        }
    }
    for name in asked_for() {
        ranking.rank(name);
    }
    let mut next = 0;
    while next < ranking.ranked.len() {
        let name = ranking.ranked[next];
        next += 1;
        for header in world.of(name).into_iter().rev() {
            for requirement in depends(header) {
                ranking.requirement(&world, requirement);
            }
        }
    }
    for name in &names {
        ranking.rank(name);
    }
    let ranked = ranking.ranked;

    // For each name, its candidates from the worst to the best, each
    // preferred absent.
    for name in ranked {
        let mut versions = of_name(name);
        // the worst is of the repository that comes last, and of those the
        // oldest
        versions.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.id.version.cmp(&b.id.version))
        });
        // What is older than the installed package of the name is worse than
        // everything that is not, the installed one among it: so nothing
        // moves a package back that was not asked to by its version. And of
        // what is not older, only the first repository that has the name is
        // better than the installed package: where that repository has
        // nothing newer, the package stays, whatever a later one has.
        if let Some(held) = versions
            .iter()
            .find(|candidate| candidate.installed)
            .map(|candidate| candidate.id.version.clone())
        {
            let first = versions.iter().map(|candidate| candidate.priority).min();
            let (older, mut rest): (Vec<_>, Vec<_>) = versions
                .into_iter()
                .partition(|candidate| candidate.id.version < held);
            if let Some(place) = rest.iter().position(|candidate| candidate.installed)
                && Some(rest[place].priority) != first
            {
                let installed = rest.remove(place);
                let below = rest
                    .iter()
                    .position(|candidate| Some(candidate.priority) == first)
                    .unwrap_or(rest.len());
                rest.insert(below, installed);
            }
            versions = older;
            versions.extend(rest);
        }
        let keep = options.policy == Policy::Installed && !upgrade && !newest_first.contains(name);
        if keep && let Some(place) = versions.iter().position(|candidate| candidate.installed) {
            let installed = versions.remove(place);
            versions.push(installed);
        }
        for candidate in versions {
            problem.prefer(candidate.var.negative());
        }
    }

    // --- the search, and what it gives ---
    let limits = Limits {
        max_decisions: options.max_decisions,
    };
    let report = problem
        .solve_with(limits)
        .expect("every clause and preference names a variable of the problem, once");
    match report.outcome {
        Outcome::Sat(model) => {
            let mut solution = Solution::default();
            for candidate in &candidates {
                match (model.value(candidate.var), candidate.installed) {
                    (true, false) => solution.install.push(candidate.id.clone()),
                    (false, true) => solution.remove.push(candidate.id.clone()),
                    _ => {}
                }
            }
            Ok(solution)
        }
        Outcome::Unsat(core) => Err(Error::Unsolvable {
            reasons: core
                .clauses
                .into_iter()
                .map(|index| reasons[index].clone())
                .collect(),
            minimal: core.minimal,
        }),
        Outcome::Limit => Err(Error::TooHard(options.max_decisions.unwrap_or(u64::MAX))),
    }
}

/// The names in the order they are ranked, each where it first comes up.
struct Ranking<'n> {
    names: &'n BTreeSet<PackageName>,
    seen: BTreeSet<&'n PackageName>,
    ranked: Vec<&'n PackageName>,
}

impl Ranking<'_> {
    fn rank(&mut self, name: &PackageName) {
        // only a name that matters has candidates to rank
        if let Some(name) = self.names.get(name)
            && self.seen.insert(name)
        {
            self.ranked.push(name);
        }
    }

    /// Rank the names a requirement brings up: the names of the other
    /// packages that meet it, from the last by name to the first, and then
    /// its own.
    ///
    /// Of the names that can meet a requirement, the one ranked last is the
    /// one that is chosen, since those before it are avoided first. So the
    /// requirement's own name is chosen before a package that provides it,
    /// and of those that provide it, the first by name.
    fn requirement(&mut self, world: &World<'_>, requirement: &Requirement) {
        let mut others: Vec<&PackageName> = world
            .meeting(requirement)
            .into_iter()
            .map(|(name, _)| name)
            .filter(|name| **name != requirement.name)
            .collect();
        others.dedup();
        for name in others.into_iter().rev() {
            self.rank(name);
        }
        self.rank(&requirement.name);
    }
}

/// A package that may be in the tree afterwards.
struct Candidate<'a> {
    id: Id,
    header: &'a Header,
    var: Var,
    /// The place of the repository it is from, and the last of all for an
    /// installed package that no repository has.
    priority: u32,
    /// Whether it is in the tree now.
    installed: bool,
}

/// The `depends` requirements of a package, in the order of its header.
fn depends(header: &Header) -> impl Iterator<Item = &Requirement> {
    header
        .requirements
        .iter()
        .filter(|requirement| requirement.method == Method::Depends)
}

/// Every package there is: the pool's, and the installed ones, whose headers
/// stand for their ids whatever the pool has under them.
struct World<'a> {
    packages: BTreeMap<&'a PackageName, BTreeMap<&'a Version, &'a Header>>,
    /// For a name, the packages that provide it, in order.
    providers: BTreeMap<&'a PackageName, BTreeSet<(&'a PackageName, &'a Version)>>,
}

impl<'a> World<'a> {
    fn new(pool: &'a Pool, held: &'a BTreeMap<PackageName, &'a Installed>) -> World<'a> {
        let mut packages: BTreeMap<&PackageName, BTreeMap<&Version, &Header>> = BTreeMap::new();
        for (name, versions) in &pool.packages {
            let known = packages.entry(name).or_default();
            for (version, (_, _, header)) in versions {
                known.insert(version, header);
            }
        }
        for (name, package) in held {
            packages
                .entry(name)
                .or_default()
                .insert(&package.header.version, &package.header);
        }
        let mut providers: BTreeMap<&PackageName, BTreeSet<(&PackageName, &Version)>> =
            BTreeMap::new();
        for (name, versions) in &packages {
            for (version, header) in versions {
                for provided in &header.requirements {
                    if provided.method == Method::Provides {
                        providers
                            .entry(&provided.name)
                            .or_default()
                            .insert((*name, *version));
                    }
                }
            }
        }
        World {
            packages,
            providers,
        }
    }

    /// The packages of a name, from the oldest version to the newest.
    fn of(&self, name: &PackageName) -> Vec<&'a Header> {
        self.packages
            .get(name)
            .map(|versions| versions.values().copied().collect())
            .unwrap_or_default()
    }

    /// The packages that meet `requirement`, in order: by name, then from the
    /// oldest version to the newest.
    fn meeting(&self, requirement: &Requirement) -> Vec<(&'a PackageName, &'a Version)> {
        let mut found: BTreeSet<(&PackageName, &Version)> = BTreeSet::new();
        if let Some((name, versions)) = self.packages.get_key_value(&requirement.name) {
            for (version, header) in versions {
                if meets(header, requirement) {
                    found.insert((*name, *version));
                }
            }
        }
        for (name, version) in self.providers.get(&requirement.name).into_iter().flatten() {
            if meets(self.packages[name][version], requirement) {
                found.insert((*name, *version));
            }
        }
        found.into_iter().collect()
    }
}

/// The names the jobs remove, each with the place of the job that removes it,
/// after the jobs have been looked at for what cannot be asked. Only what is
/// installed is looked at: the pool takes no part.
fn removals(
    held: &BTreeMap<PackageName, &Installed>,
    jobs: &[Job],
) -> Result<BTreeMap<PackageName, usize>> {
    let mut removed: BTreeMap<PackageName, usize> = BTreeMap::new();
    for (place, job) in jobs.iter().enumerate() {
        match job {
            Job::Update(name) if !held.contains_key(name) => {
                return Err(Error::NotInstalled(name.to_string()));
            }
            Job::Remove { name, dependents } => {
                let Some(package) = held.get(name) else {
                    return Err(Error::NotInstalled(name.to_string()));
                };
                if package.frozen {
                    return Err(Error::Frozen(name.to_string()));
                }
                removed.entry(name.clone()).or_insert(place);
                if *dependents == Dependents::Keep {
                    continue;
                }
                // Whatever has a requirement that only what is removed
                // meets goes too, and then whatever needed that.
                loop {
                    let taken = held.iter().find(|(name, package)| {
                        !removed.contains_key(*name)
                            && depends(&package.header).any(|requirement| {
                                let mut by_removed = false;
                                let mut by_staying = false;
                                for (other, package) in held {
                                    if meets(&package.header, requirement) {
                                        if removed.contains_key(other) {
                                            by_removed = true;
                                        } else {
                                            by_staying = true;
                                        }
                                    }
                                }
                                by_removed && !by_staying
                            })
                    });
                    let Some((name, package)) = taken else { break };
                    if package.frozen {
                        return Err(Error::Frozen(name.to_string()));
                    }
                    removed.insert(name.clone(), place);
                }
            }
            _ => {}
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_to_install_is_held_to_the_rules_of_a_requirement() {
        let pool = Pool::new("linux-arm64".parse().unwrap()).unwrap();
        // an operator that needs a version, and none: what no program can
        // make, and is looked for all the same
        let asked = Requirement {
            operator: Operator::Gte,
            ..Requirement::any("a.example/app".parse().unwrap(), Method::Depends)
        };
        let error = solve(&pool, &[], &[Job::Install(asked)], &Options::default());
        assert!(matches!(error, Err(Error::InvalidRequirement(_))));
    }
}
