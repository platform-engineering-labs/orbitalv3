//! Solving against the rules in `Design.md`: what is installed and removed
//! for what is asked, and why not when it cannot be had.
//!
//! The cases are the cross-implementation test vectors. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(feature = "solve")]

mod common;

use orbital::{
    Error, Header, Metadata, PackageName, Platform, Request, Requirement,
    solve::{self, Installed, Job, Options, Policy, Pool},
};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};

/// When every package of the cases is built, unless it says otherwise.
const BUILT: &str = "20261221T093000Z";
/// Whose every package of the cases is, unless it says otherwise.
const PUBLISHER: &str = "a.example";

/// A package there is to install.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Offered {
    /// Its header, as JSON text.
    header: String,
    /// The place of the repository it is from, where 0 is the first.
    #[serde(default, skip_serializing_if = "is_zero")]
    priority: u32,
}

fn is_zero(priority: &u32) -> bool {
    *priority == 0
}

/// A package of the first repository.
fn first(header: String) -> Offered {
    Offered {
        header,
        priority: 0,
    }
}

/// A package of a repository that comes later: the second is 1.
fn later(priority: u32, header: String) -> Offered {
    Offered { header, priority }
}

/// A package that is installed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Held {
    /// Its header, as JSON text.
    header: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    frozen: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    requested: bool,
}

/// One thing that is asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Asked {
    /// `install`, `remove`, `update` or `upgrade`.
    job: String,
    /// What it is asked of. For `install`, a request: a name, or a name and
    /// a version. For `remove` and `update`, a name. For `upgrade`, nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    package: Option<String>,
    /// For `remove`: take what needs it too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    dependents: bool,
}

/// What solving gives.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// `ok`, or an error code.
    result: String,
    /// For `ok`: the ids to install and to remove, each in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    install: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remove: Option<Vec<String>>,
    /// For `unsolvable`: the reasons, in order, and whether leaving any one
    /// of them out would let the rest be met.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reasons: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    minimal: Option<bool>,
}

impl Outcome {
    /// Install and remove the packages written short, like `app@1.0.0`.
    fn ok(install: &[&str], remove: &[&str]) -> Outcome {
        let ids = |short: &[&str]| Some(short.iter().map(|short| id(short)).collect());
        Outcome {
            result: "ok".to_string(),
            install: ids(install),
            remove: ids(remove),
            reasons: None,
            minimal: None,
        }
    }

    fn err(code: &str) -> Outcome {
        Outcome {
            result: code.to_string(),
            install: None,
            remove: None,
            reasons: None,
            minimal: None,
        }
    }

    fn unsolvable(reasons: &[String]) -> Outcome {
        Outcome {
            reasons: Some(reasons.to_vec()),
            minimal: Some(true),
            ..Outcome::err("unsolvable")
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// The platform of the machine.
    host: String,
    /// The packages there are, in the order they are given to the pool.
    pool: Vec<Offered>,
    installed: Vec<Held>,
    jobs: Vec<Asked>,
    /// `updated` or `installed`.
    policy: String,
    /// The most decisions the search may make, if it has a limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    limit: Option<u64>,
    /// That the tree have only what the jobs ask for and what that needs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    exact: bool,
    expect: Outcome,
}

impl Case {
    fn run(&self) -> Outcome {
        let solved = || -> orbital::Result<solve::Solution> {
            let mut pool = Pool::new(self.host.parse()?)?;
            for offered in &self.pool {
                pool.add(
                    Header::from_json(offered.header.as_bytes())?,
                    offered.priority,
                )?;
            }
            let mut installed = Vec::new();
            for held in &self.installed {
                installed.push(Installed::new(
                    Header::from_json(held.header.as_bytes())?,
                    held.frozen,
                    held.requested,
                )?);
            }
            let mut jobs = Vec::new();
            for asked in &self.jobs {
                let package = asked.package.as_deref().unwrap_or_default();
                jobs.push(match asked.job.as_str() {
                    "install" => {
                        let request: Request = package.parse()?;
                        let name = request.reference.package_name().expect("a publisher");
                        Job::Install(request.requirement(name))
                    }
                    "remove" => Job::Remove {
                        name: package.parse()?,
                        dependents: match asked.dependents {
                            true => solve::Dependents::Remove,
                            false => solve::Dependents::Keep,
                        },
                    },
                    "update" => Job::Update(package.parse()?),
                    "upgrade" => Job::Upgrade,
                    other => panic!("unknown job {other}"),
                });
            }
            let options = Options {
                policy: match self.policy.as_str() {
                    "updated" => Policy::Updated,
                    "installed" => Policy::Installed,
                    other => panic!("unknown policy {other}"),
                },
                max_decisions: self.limit,
                exact: self.exact,
            };
            solve::solve(&pool, &installed, &jobs, &options)
        };
        match solved() {
            Ok(solution) => Outcome {
                result: "ok".to_string(),
                install: Some(solution.install.iter().map(ToString::to_string).collect()),
                remove: Some(solution.remove.iter().map(ToString::to_string).collect()),
                reasons: None,
                minimal: None,
            },
            Err(Error::Unsolvable { reasons, minimal }) => Outcome {
                reasons: Some(reasons.iter().map(ToString::to_string).collect()),
                minimal: Some(minimal),
                ..Outcome::err("unsolvable")
            },
            Err(error) => Outcome::err(pelz::Code::code(&error)),
        }
    }
}

// --- writing a case ---

/// A name written short: `app` is `a.example/app`, and one with a publisher
/// is itself.
fn name(short: &str) -> String {
    match short.contains('/') {
        true => short.to_string(),
        false => format!("{PUBLISHER}/{short}"),
    }
}

/// A version written short: `1.0.0` is the build of it at `BUILT`, and one
/// with a build time is itself.
fn version(short: &str) -> String {
    match short.contains('_') {
        true => short.to_string(),
        false => format!("{short}_{BUILT}"),
    }
}

/// An id written short: `app@1.0.0`.
fn id(short: &str) -> String {
    let (package, release) = short.split_once('@').expect("name@version");
    format!("{}@{}", name(package), version(release))
}

/// A requirement written short: `depends lib`, `depends lib GTE 2.0.0`,
/// `conflicts old`, `provides virtual EQ 1.0.0`. The version is as written:
/// one without a build time stands for every build of the release.
fn requirement(short: &str) -> Requirement {
    let mut parts = short.split(' ');
    let method = parts.next().unwrap().parse().unwrap();
    let package: PackageName = name(parts.next().unwrap()).parse().unwrap();
    let requirement = match (parts.next(), parts.next()) {
        (None, _) => Requirement::any(package, method),
        (Some(operator), Some(release)) => Requirement::new(
            package,
            method,
            operator.parse().unwrap(),
            release.parse().unwrap(),
        )
        .unwrap(),
        _ => panic!("{short}"),
    };
    requirement.validate().unwrap();
    requirement
}

/// The header of the package `short`, like `app@1.0.0`, for `platform`, with
/// the requirements written short.
fn package_on(platform: &str, short: &str, requirements: &[&str]) -> String {
    let (package, release) = short.split_once('@').expect("name@version");
    let package: PackageName = name(package).parse().unwrap();
    let platform: Platform = platform.parse().unwrap();
    let header = Header {
        name: package.name,
        version: version(release).parse().unwrap(),
        publisher: package.publisher,
        originator: None,
        license: None,
        arch: platform.arch(),
        os: platform.os(),
        summary: String::new(),
        description: String::new(),
        requirements: requirements
            .iter()
            .map(|short| requirement(short))
            .collect(),
        metadata: Metadata::new(),
    };
    header.to_json().unwrap()
}

/// A package for every platform.
fn package(short: &str, requirements: &[&str]) -> String {
    package_on("all-all", short, requirements)
}

/// A package that is installed because something needed it.
fn held(header: String) -> Held {
    Held {
        header,
        frozen: false,
        requested: false,
    }
}

/// A package that is installed because it was asked for.
fn asked_for(header: String) -> Held {
    Held {
        requested: true,
        ..held(header)
    }
}

fn frozen(header: String) -> Held {
    Held {
        frozen: true,
        ..asked_for(header)
    }
}

fn install(request: &str) -> Asked {
    let package = match request.split_once('@') {
        Some((package, release)) => format!("{}@{release}", name(package)),
        None => name(request),
    };
    Asked {
        job: "install".to_string(),
        package: Some(package),
        dependents: false,
    }
}

fn remove(package: &str) -> Asked {
    Asked {
        job: "remove".to_string(),
        package: Some(name(package)),
        dependents: false,
    }
}

fn remove_with_dependents(package: &str) -> Asked {
    Asked {
        dependents: true,
        ..remove(package)
    }
}

fn update(package: &str) -> Asked {
    Asked {
        job: "update".to_string(),
        package: Some(name(package)),
        dependents: false,
    }
}

fn upgrade() -> Asked {
    Asked {
        job: "upgrade".to_string(),
        package: None,
        dependents: false,
    }
}

// --- reasons, as they are written ---

fn job(place: usize) -> String {
    format!("job {place}")
}

fn stays(package: &str) -> String {
    format!("installed {}", name(package))
}

fn is_frozen(short: &str) -> String {
    format!("frozen {}", id(short))
}

/// `depends app@1.0.0 on lib GTE 2.0.0`, written short.
fn needs(short: &str, on: &str) -> String {
    let mut parts = on.splitn(2, ' ');
    let package = name(parts.next().unwrap());
    let rest = parts.next().unwrap_or("ANY");
    format!("depends {} on {package} {rest}", id(short))
}

fn conflict(short: &str, with: &str) -> String {
    format!("conflicts {} with {}", id(short), id(with))
}

fn one_version(older: &str, newer: &str) -> String {
    format!("one-version {} {}", id(older), id(newer))
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    let mut add = |name: &str,
                   policy: &str,
                   pool: Vec<String>,
                   installed: Vec<Held>,
                   jobs: Vec<Asked>,
                   expect: Outcome| {
        out.push(Case {
            name: name.to_string(),
            host: "linux-arm64".to_string(),
            pool: pool.into_iter().map(first).collect(),
            installed,
            jobs,
            policy: policy.to_string(),
            limit: None,
            exact: false,
            expect,
        });
    };

    // --- installing ---

    add(
        "the-newest-version-is-installed",
        "updated",
        vec![
            package("app@1.0.0", &[]),
            package("app@2.0.0", &[]),
            package("app@1.5.0", &[]),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@2.0.0"], &[]),
    );
    add(
        "the-newer-build-of-a-release-is-installed",
        "updated",
        vec![
            package("app@1.0.0_20261221T093000Z", &[]),
            package("app@1.0.0_20261222T093000Z", &[]),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0_20261222T093000Z"], &[]),
    );
    add(
        "a-release-is-asked-for",
        "updated",
        vec![
            package("app@1.0.0_20261221T093000Z", &[]),
            package("app@1.0.0_20261222T093000Z", &[]),
            package("app@2.0.0", &[]),
        ],
        vec![],
        vec![install("app@1.0.0")],
        Outcome::ok(&["app@1.0.0_20261222T093000Z"], &[]),
    );
    add(
        "a-build-is-asked-for",
        "updated",
        vec![
            package("app@1.0.0_20261221T093000Z", &[]),
            package("app@1.0.0_20261222T093000Z", &[]),
        ],
        vec![],
        vec![install("app@1.0.0_20261221T093000Z")],
        Outcome::ok(&["app@1.0.0_20261221T093000Z"], &[]),
    );
    add(
        "what-a-package-needs-comes-with-it",
        "updated",
        vec![
            package("app@1.0.0", &["depends lib", "depends tool GTE 2.0.0"]),
            package("lib@1.0.0", &["depends base"]),
            package("base@1.0.0", &[]),
            package("tool@1.0.0", &[]),
            package("tool@2.0.0", &[]),
            package("tool@3.0.0", &[]),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0", "base@1.0.0", "lib@1.0.0", "tool@3.0.0"], &[]),
    );
    // what a version that is not chosen needs is not installed
    add(
        "nothing-is-installed-that-nothing-needs",
        "updated",
        vec![
            package("app@1.0.0", &["depends old"]),
            package("app@2.0.0", &["depends new"]),
            package("old@1.0.0", &[]),
            package("new@1.0.0", &[]),
            package("other@1.0.0", &[]),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@2.0.0", "new@1.0.0"], &[]),
    );
    // the newest cannot be installed, so the next is
    add(
        "the-newest-that-can-be-installed",
        "updated",
        vec![
            package("app@1.0.0", &["depends lib"]),
            package("app@2.0.0", &["depends lib GTE 2.0.0"]),
            package("lib@1.0.0", &[]),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0", "lib@1.0.0"], &[]),
    );
    add(
        "what-is-installed-is-not-installed-again",
        "updated",
        vec![package("app@1.0.0", &[])],
        vec![asked_for(package("app@1.0.0", &[]))],
        vec![install("app")],
        Outcome::ok(&[], &[]),
    );
    add(
        "nothing-is-asked",
        "updated",
        vec![package("app@1.0.0", &[])],
        vec![asked_for(package("app@1.0.0", &[]))],
        vec![],
        Outcome::ok(&[], &[]),
    );
    // an older release is asked for, and takes the place of the newer
    add(
        "an-older-release-is-asked-for",
        "updated",
        vec![package("app@1.0.0", &[]), package("app@2.0.0", &[])],
        vec![asked_for(package("app@2.0.0", &[]))],
        vec![install("app@1.0.0")],
        Outcome::ok(&["app@1.0.0"], &["app@2.0.0"]),
    );
    // the first that is asked for gets its newest, and the second what is left
    add(
        "the-first-asked-for-comes-first",
        "updated",
        vec![
            package("one@1.0.0", &[]),
            package("one@2.0.0", &["conflicts two GTE 2.0.0"]),
            package("two@1.0.0", &[]),
            package("two@2.0.0", &[]),
        ],
        vec![],
        vec![install("one"), install("two")],
        Outcome::ok(&["one@2.0.0", "two@1.0.0"], &[]),
    );
    add(
        "the-first-asked-for-comes-first-the-other-way",
        "updated",
        vec![
            package("one@1.0.0", &[]),
            package("one@2.0.0", &["conflicts two GTE 2.0.0"]),
            package("two@1.0.0", &[]),
            package("two@2.0.0", &[]),
        ],
        vec![],
        vec![install("two"), install("one")],
        Outcome::ok(&["one@1.0.0", "two@2.0.0"], &[]),
    );

    // --- what cannot be installed ---

    add(
        "nothing-of-that-name",
        "updated",
        vec![package("app@1.0.0", &[])],
        vec![],
        vec![install("missing")],
        Outcome::unsolvable(&[job(0)]),
    );
    add(
        "no-such-version",
        "updated",
        vec![package("app@1.0.0", &[])],
        vec![],
        vec![install("app@2.0.0")],
        Outcome::unsolvable(&[job(0)]),
    );
    add(
        "what-it-needs-is-not-there",
        "updated",
        vec![
            package("app@1.0.0", &["depends lib GTE 2.0.0"]),
            package("lib@1.0.0", &[]),
        ],
        vec![],
        vec![install("app")],
        Outcome::unsolvable(&[job(0), needs("app@1.0.0", "lib GTE 2.0.0")]),
    );
    // two packages need one name at two releases, and a tree has one
    add(
        "two-releases-of-one-name-are-needed",
        "updated",
        vec![
            package("one@1.0.0", &["depends lib EQ 1.0.0"]),
            package("two@1.0.0", &["depends lib EQ 2.0.0"]),
            package("lib@1.0.0", &[]),
            package("lib@2.0.0", &[]),
        ],
        vec![],
        vec![install("one"), install("two")],
        Outcome::unsolvable(&[
            job(0),
            job(1),
            needs("one@1.0.0", "lib EQ 1.0.0"),
            needs("two@1.0.0", "lib EQ 2.0.0"),
            one_version("lib@1.0.0", "lib@2.0.0"),
        ]),
    );
    add(
        "a-package-for-another-machine",
        "updated",
        vec![package_on("darwin-arm64", "app@1.0.0", &[])],
        vec![],
        vec![install("app")],
        Outcome::unsolvable(&[job(0)]),
    );
    // the one for this machine is offered, and the one for another is not
    add(
        "a-package-for-this-machine-and-another",
        "updated",
        vec![
            package_on("linux-arm64", "app@1.0.0", &[]),
            package_on("linux-x8664", "app@2.0.0", &[]),
            package_on("linux-all", "app@1.5.0", &[]),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@1.5.0"], &[]),
    );

    // --- conflicts ---

    add(
        "what-conflicts-with-what-is-installed",
        "updated",
        vec![
            package("app@1.0.0", &["conflicts other"]),
            package("other@1.0.0", &[]),
        ],
        vec![asked_for(package("other@1.0.0", &[]))],
        vec![install("app")],
        Outcome::unsolvable(&[job(0), stays("other"), conflict("app@1.0.0", "other@1.0.0")]),
    );
    // removing the other in the same request is how to have it
    add(
        "what-conflicts-with-what-is-removed",
        "updated",
        vec![
            package("app@1.0.0", &["conflicts other"]),
            package("other@1.0.0", &[]),
        ],
        vec![asked_for(package("other@1.0.0", &[]))],
        vec![install("app"), remove("other")],
        Outcome::ok(&["app@1.0.0"], &["other@1.0.0"]),
    );
    // a version that does not conflict is chosen
    add(
        "a-version-that-does-not-conflict",
        "updated",
        vec![
            package("app@1.0.0", &[]),
            package("app@2.0.0", &["conflicts other LTE 1.0.0"]),
            package("other@1.0.0", &[]),
        ],
        vec![frozen(package("other@1.0.0", &[]))],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0"], &[]),
    );
    // what is installed conflicts with what is asked for
    add(
        "what-is-installed-conflicts-with-it",
        "updated",
        vec![
            package("app@1.0.0", &[]),
            package("other@1.0.0", &["conflicts app"]),
        ],
        vec![asked_for(package("other@1.0.0", &["conflicts app"]))],
        vec![install("app")],
        Outcome::unsolvable(&[job(0), stays("other"), conflict("other@1.0.0", "app@1.0.0")]),
    );

    // --- what is installed stays ---

    // what is installed and is in no repository stays
    add(
        "what-no-repository-has-stays",
        "updated",
        vec![package("app@1.0.0", &[])],
        vec![held(package("gone@1.0.0", &[]))],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0"], &[]),
    );
    // what is installed must still have what it needs
    add(
        "what-is-installed-keeps-what-it-needs",
        "updated",
        vec![
            package("app@1.0.0", &["conflicts lib"]),
            package("user@1.0.0", &["depends lib"]),
            package("lib@1.0.0", &[]),
        ],
        vec![
            asked_for(package("user@1.0.0", &["depends lib"])),
            held(package("lib@1.0.0", &[])),
        ],
        vec![install("app"), remove("lib")],
        Outcome::unsolvable(&[job(1), stays("user"), needs("user@1.0.0", "lib")]),
    );

    // --- the policy ---

    // everything is as new as it can be
    add(
        "updated-brings-everything-up",
        "updated",
        vec![
            package("app@1.0.0", &["depends lib"]),
            package("lib@1.0.0", &[]),
            package("lib@2.0.0", &[]),
            package("other@1.0.0", &[]),
            package("other@2.0.0", &[]),
        ],
        vec![
            held(package("lib@1.0.0", &[])),
            asked_for(package("other@1.0.0", &[])),
        ],
        vec![install("app")],
        Outcome::ok(
            &["app@1.0.0", "lib@2.0.0", "other@2.0.0"],
            &["lib@1.0.0", "other@1.0.0"],
        ),
    );
    // what is installed is kept, and only what is asked for is new
    add(
        "installed-keeps-what-there-is",
        "installed",
        vec![
            package("app@1.0.0", &["depends lib"]),
            package("lib@1.0.0", &[]),
            package("lib@2.0.0", &[]),
            package("other@1.0.0", &[]),
            package("other@2.0.0", &[]),
        ],
        vec![
            held(package("lib@1.0.0", &[])),
            asked_for(package("other@1.0.0", &[])),
        ],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0"], &[]),
    );
    // what is installed gives way when what is asked for needs a newer one
    add(
        "installed-gives-way-to-what-is-needed",
        "installed",
        vec![
            package("app@1.0.0", &["depends lib GTE 2.0.0"]),
            package("lib@1.0.0", &[]),
            package("lib@2.0.0", &[]),
            package("lib@3.0.0", &[]),
        ],
        vec![held(package("lib@1.0.0", &[]))],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0", "lib@3.0.0"], &["lib@1.0.0"]),
    );
    add(
        "installed-with-an-update",
        "installed",
        vec![
            package("lib@1.0.0", &[]),
            package("lib@2.0.0", &[]),
            package("other@1.0.0", &[]),
            package("other@2.0.0", &[]),
        ],
        vec![
            asked_for(package("lib@1.0.0", &[])),
            asked_for(package("other@1.0.0", &[])),
        ],
        vec![update("lib")],
        Outcome::ok(&["lib@2.0.0"], &["lib@1.0.0"]),
    );
    add(
        "installed-with-an-upgrade",
        "installed",
        vec![
            package("lib@1.0.0", &[]),
            package("lib@2.0.0", &[]),
            package("other@1.0.0", &[]),
            package("other@2.0.0", &[]),
        ],
        vec![
            held(package("lib@1.0.0", &[])),
            asked_for(package("other@1.0.0", &[])),
        ],
        vec![upgrade()],
        Outcome::ok(&["lib@2.0.0", "other@2.0.0"], &["lib@1.0.0", "other@1.0.0"]),
    );
    // an update that cannot be had leaves the package as it is
    add(
        "an-update-that-cannot-be-had",
        "installed",
        vec![
            package("lib@1.0.0", &[]),
            package("lib@2.0.0", &["depends missing"]),
        ],
        vec![asked_for(package("lib@1.0.0", &[]))],
        vec![update("lib")],
        Outcome::ok(&[], &[]),
    );

    // --- frozen ---

    add(
        "a-frozen-package-is-not-updated",
        "updated",
        vec![package("lib@1.0.0", &[]), package("lib@2.0.0", &[])],
        vec![frozen(package("lib@1.0.0", &[]))],
        vec![upgrade()],
        Outcome::ok(&[], &[]),
    );
    // a frozen package meets a requirement only if it does meet it
    add(
        "a-frozen-package-does-not-meet-what-it-does-not-meet",
        "updated",
        vec![
            package("app@1.0.0", &["depends lib GTE 2.0.0"]),
            package("lib@1.0.0", &[]),
            package("lib@2.0.0", &[]),
        ],
        vec![frozen(package("lib@1.0.0", &[]))],
        vec![install("app")],
        Outcome::unsolvable(&[
            job(0),
            is_frozen("lib@1.0.0"),
            needs("app@1.0.0", "lib GTE 2.0.0"),
            one_version("lib@1.0.0", "lib@2.0.0"),
        ]),
    );
    add(
        "another-version-of-a-frozen-package",
        "updated",
        vec![package("lib@1.0.0", &[]), package("lib@2.0.0", &[])],
        vec![frozen(package("lib@1.0.0", &[]))],
        vec![install("lib@2.0.0")],
        Outcome::unsolvable(&[
            job(0),
            is_frozen("lib@1.0.0"),
            one_version("lib@1.0.0", "lib@2.0.0"),
        ]),
    );
    add(
        "removing-a-frozen-package",
        "updated",
        vec![],
        vec![frozen(package("lib@1.0.0", &[]))],
        vec![remove("lib")],
        Outcome::err("frozen"),
    );

    // --- removing ---

    add(
        "a-package-is-removed",
        "updated",
        vec![package("app@1.0.0", &[])],
        vec![
            asked_for(package("app@1.0.0", &[])),
            held(package("lib@1.0.0", &[])),
        ],
        vec![remove("app")],
        Outcome::ok(&[], &["app@1.0.0"]),
    );
    add(
        "removing-what-is-not-installed",
        "updated",
        vec![package("app@1.0.0", &[])],
        vec![],
        vec![remove("app")],
        Outcome::err("not-installed"),
    );
    add(
        "updating-what-is-not-installed",
        "updated",
        vec![package("app@1.0.0", &[])],
        vec![],
        vec![update("app")],
        Outcome::err("not-installed"),
    );
    // what another needs is not removed from under it
    add(
        "removing-what-another-needs",
        "updated",
        vec![],
        vec![
            asked_for(package("app@1.0.0", &["depends lib"])),
            held(package("lib@1.0.0", &[])),
        ],
        vec![remove("lib")],
        Outcome::unsolvable(&[job(0), stays("app"), needs("app@1.0.0", "lib")]),
    );
    add(
        "removing-it-with-what-needs-it",
        "updated",
        vec![],
        vec![
            asked_for(package("app@1.0.0", &["depends lib"])),
            held(package("lib@1.0.0", &["depends base"])),
            held(package("base@1.0.0", &[])),
            asked_for(package("user@1.0.0", &["depends app"])),
            asked_for(package("other@1.0.0", &["depends base"])),
        ],
        vec![remove_with_dependents("lib")],
        Outcome::ok(&[], &["app@1.0.0", "lib@1.0.0", "user@1.0.0"]),
    );
    // what another installed package also meets keeps what needs it
    add(
        "what-needs-it-has-another-to-turn-to",
        "updated",
        vec![],
        vec![
            asked_for(package("app@1.0.0", &["depends virtual"])),
            held(package("one@1.0.0", &["provides virtual"])),
            held(package("two@1.0.0", &["provides virtual"])),
        ],
        vec![remove_with_dependents("one")],
        Outcome::ok(&[], &["one@1.0.0"]),
    );
    add(
        "what-needs-it-is-frozen",
        "updated",
        vec![],
        vec![
            frozen(package("app@1.0.0", &["depends lib"])),
            held(package("lib@1.0.0", &[])),
        ],
        vec![remove_with_dependents("lib")],
        Outcome::err("frozen"),
    );

    // --- provides ---

    // one of the packages that provide a name is installed for it: the
    // first by name, when nothing else tells them apart
    add(
        "a-name-that-is-provided",
        "updated",
        vec![
            package("app@1.0.0", &["depends virtual"]),
            package("one@1.0.0", &["provides virtual"]),
            package("two@1.0.0", &["provides virtual"]),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0", "one@1.0.0"], &[]),
    );
    // a package of the name itself is chosen before one that provides it
    add(
        "the-name-itself-before-what-provides-it",
        "updated",
        vec![
            package("app@1.0.0", &["depends lib"]),
            package("alt@9.0.0", &["provides lib"]),
            package("lib@1.0.0", &[]),
            package("zed@9.0.0", &["provides lib"]),
        ],
        vec![],
        vec![install("app"), install("lib")],
        Outcome::ok(&["app@1.0.0", "lib@1.0.0"], &[]),
    );
    // and one that provides it is chosen when the name itself cannot be
    add(
        "what-provides-it-when-the-name-itself-cannot-be",
        "updated",
        vec![
            package("app@1.0.0", &["depends lib"]),
            package("alt@9.0.0", &["provides lib"]),
            package("lib@1.0.0", &["depends missing"]),
            package("zed@9.0.0", &["provides lib"]),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["alt@9.0.0", "app@1.0.0"], &[]),
    );
    // a package that provides a name and no version of it does not meet a
    // requirement for a version
    add(
        "a-provided-name-has-no-version",
        "updated",
        vec![
            package("app@1.0.0", &["depends virtual GTE 1.0.0"]),
            package("one@1.0.0", &["provides virtual"]),
        ],
        vec![],
        vec![install("app")],
        Outcome::unsolvable(&[job(0), needs("app@1.0.0", "virtual GTE 1.0.0")]),
    );
    add(
        "a-provided-release",
        "updated",
        vec![
            package("app@1.0.0", &["depends virtual GTE 2.0.0"]),
            package("one@1.0.0", &["provides virtual EQ 1.0.0"]),
            package("two@1.0.0", &["provides virtual EQ 2.5.0"]),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0", "two@1.0.0"], &[]),
    );
    // a build is asked for, and a provided release is not a build
    add(
        "a-provided-release-is-not-a-build",
        "updated",
        vec![
            package("app@1.0.0", &["depends virtual EXQ 1.0.0_20261221T093000Z"]),
            package("one@1.0.0", &["provides virtual EQ 1.0.0"]),
        ],
        vec![],
        vec![install("app")],
        Outcome::unsolvable(&[
            job(0),
            needs("app@1.0.0", "virtual EXQ 1.0.0_20261221T093000Z"),
        ]),
    );
    add(
        "a-provided-name-is-asked-for",
        "updated",
        vec![package("one@1.0.0", &["provides virtual"])],
        vec![],
        vec![install("virtual")],
        Outcome::ok(&["one@1.0.0"], &[]),
    );
    // two packages that provide one name may both be in a tree
    add(
        "two-that-provide-one-name",
        "updated",
        vec![
            package("one@1.0.0", &["provides virtual"]),
            package("two@1.0.0", &["provides virtual"]),
        ],
        vec![],
        vec![install("one"), install("two")],
        Outcome::ok(&["one@1.0.0", "two@1.0.0"], &[]),
    );
    // A package that was renamed provides its old name and conflicts with
    // it. Its own provide is not what it conflicts with, and the old package
    // is.
    add(
        "a-renamed-package-and-its-old-name",
        "updated",
        vec![
            package("new@2.0.0", &["provides old", "conflicts old"]),
            package("old@1.0.0", &[]),
            package("user@1.0.0", &["depends old"]),
        ],
        vec![],
        vec![install("new"), install("user")],
        Outcome::ok(&["new@2.0.0", "user@1.0.0"], &[]),
    );
    add(
        "a-renamed-package-beside-the-old-one",
        "updated",
        vec![
            package("new@2.0.0", &["provides old", "conflicts old"]),
            package("old@1.0.0", &[]),
        ],
        vec![asked_for(package("old@1.0.0", &[]))],
        vec![install("new")],
        Outcome::unsolvable(&[job(0), stays("old"), conflict("new@2.0.0", "old@1.0.0")]),
    );
    // a rename as it is done: a last, empty package of the old name that
    // needs the new one
    add(
        "a-rename-by-a-last-package",
        "updated",
        vec![
            package("old@1.0.0", &[]),
            package("old@1.0.1", &["depends new"]),
            package("new@2.0.0", &[]),
        ],
        vec![asked_for(package("old@1.0.0", &[]))],
        vec![upgrade()],
        Outcome::ok(&["new@2.0.0", "old@1.0.1"], &["old@1.0.0"]),
    );
    // another publisher's package of the same short name is another package
    add(
        "the-same-name-of-another-publisher",
        "updated",
        vec![
            package("app@1.0.0", &["depends lib"]),
            package("b.example/lib@9.0.0", &[]),
            package("lib@1.0.0", &[]),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0", "lib@1.0.0"], &[]),
    );

    // --- repositories, in the order they are used ---

    let mut from = |name: &str,
                    policy: &str,
                    pool: Vec<Offered>,
                    installed: Vec<Held>,
                    jobs: Vec<Asked>,
                    expect: Outcome| {
        out.push(Case {
            name: name.to_string(),
            host: "linux-arm64".to_string(),
            pool,
            installed,
            jobs,
            policy: policy.to_string(),
            limit: None,
            exact: false,
            expect,
        });
    };
    // the first repository's version is chosen before a newer one of the second
    from(
        "the-first-repository-before-a-newer-version",
        "updated",
        vec![
            later(1, package("app@2.0.0", &[])),
            first(package("app@1.0.0", &[])),
            first(package("app@1.1.0", &[])),
            later(2, package("app@3.0.0", &[])),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@1.1.0"], &[]),
    );
    // and the second's is chosen when the first's cannot be installed
    from(
        "the-second-repository-when-the-first-cannot-be",
        "updated",
        vec![
            first(package("app@1.0.0", &["depends missing"])),
            later(1, package("app@2.0.0", &[])),
            later(1, package("app@2.1.0", &[])),
            later(2, package("app@3.0.0", &[])),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@2.1.0"], &[]),
    );
    from(
        "what-a-package-needs-from-the-first-repository",
        "updated",
        vec![
            first(package("app@1.0.0", &["depends lib"])),
            later(1, package("lib@2.0.0", &[])),
            first(package("lib@1.0.0", &[])),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0", "lib@1.0.0"], &[]),
    );
    // a release is asked for that only the second repository has
    from(
        "a-release-only-a-later-repository-has",
        "updated",
        vec![
            first(package("app@1.0.0", &[])),
            later(1, package("app@2.0.0", &[])),
        ],
        vec![],
        vec![install("app@2.0.0")],
        Outcome::ok(&["app@2.0.0"], &[]),
    );
    // Two repositories have the same build. It is the first's, whichever is
    // given first: here the second's needs something and the first's does not.
    from(
        "the-same-build-in-two-repositories",
        "updated",
        vec![
            later(1, package("app@1.0.0", &["depends lib"])),
            first(package("app@1.0.0", &[])),
            first(package("lib@1.0.0", &[])),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0"], &[]),
    );
    // the repository counts before the platform
    from(
        "the-repository-before-the-platform",
        "updated",
        vec![
            later(1, package_on("linux-arm64", "app@1.0.0", &["depends lib"])),
            first(package_on("all-all", "app@1.0.0", &[])),
            first(package("lib@1.0.0", &[])),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0"], &[]),
    );
    // of one repository, the build for this machine before the one for any
    from(
        "the-platform-within-a-repository",
        "updated",
        vec![
            first(package_on("all-all", "app@1.0.0", &["depends lib"])),
            first(package_on("linux-arm64", "app@1.0.0", &[])),
            first(package("lib@1.0.0", &[])),
        ],
        vec![],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0"], &[]),
    );
    // what is installed from a later repository does not give way to an
    // older package of the first: nothing moves a package back
    from(
        "updated-keeps-what-is-newer-than-the-first-repositorys",
        "updated",
        vec![
            first(package("app@1.0.0", &[])),
            later(1, package("app@2.0.0", &[])),
        ],
        vec![asked_for(package("app@2.0.0", &[]))],
        vec![upgrade()],
        Outcome::ok(&[], &[]),
    );
    // and it gives way to a newer one of the first, which is preferred to a
    // newer one of its own repository
    from(
        "updated-turns-to-what-is-newer-in-the-first-repository",
        "updated",
        vec![
            first(package("app@1.0.0", &[])),
            first(package("app@2.5.0", &[])),
            later(1, package("app@2.0.0", &[])),
            later(1, package("app@3.0.0", &[])),
        ],
        vec![asked_for(package("app@2.0.0", &[]))],
        vec![upgrade()],
        Outcome::ok(&["app@2.5.0"], &["app@2.0.0"]),
    );
    // where the first has only what is older, the package stays: what is
    // newer in a later repository does not pass the first
    from(
        "updated-stays-where-the-first-repository-has-only-what-is-older",
        "updated",
        vec![
            first(package("app@1.0.0", &[])),
            later(1, package("app@2.0.0", &[])),
            later(1, package("app@3.0.0", &[])),
        ],
        vec![asked_for(package("app@2.0.0", &[]))],
        vec![upgrade()],
        Outcome::ok(&[], &[]),
    );
    from(
        "an-update-by-name-stays-where-the-first-repository-has-only-what-is-older",
        "installed",
        vec![
            first(package("app@1.0.0", &[])),
            later(1, package("app@3.0.0", &[])),
        ],
        vec![asked_for(package("app@2.0.0", &[]))],
        vec![update("app")],
        Outcome::ok(&[], &[]),
    );
    // the repositories are still an order of preference: what is newer in a
    // later one is taken where something needs it
    from(
        "what-is-newer-in-a-later-repository-is-taken-where-it-is-needed",
        "updated",
        vec![
            first(package("app@1.0.0", &[])),
            later(1, package("app@3.0.0", &[])),
            first(package("tool@1.0.0", &["depends app GTE 3.0.0"])),
        ],
        vec![asked_for(package("app@2.0.0", &[]))],
        vec![install("tool")],
        Outcome::ok(&["app@3.0.0", "tool@1.0.0"], &["app@2.0.0"]),
    );
    from(
        "installed-keeps-what-is-from-a-later-repository",
        "installed",
        vec![
            first(package("app@1.0.0", &[])),
            later(1, package("app@2.0.0", &[])),
        ],
        vec![asked_for(package("app@2.0.0", &[]))],
        vec![install("app")],
        Outcome::ok(&[], &[]),
    );
    // An installed package that no repository has stays where all there is
    // of its name is older, and gives way to a repository's that is newer.
    from(
        "what-no-repository-has-stays-above-what-is-older",
        "updated",
        vec![first(package("app@1.0.0", &[]))],
        vec![asked_for(package("app@2.0.0", &[]))],
        vec![upgrade()],
        Outcome::ok(&[], &[]),
    );
    from(
        "what-no-repository-has-gives-way-to-what-is-newer",
        "updated",
        vec![first(package("app@3.0.0", &[]))],
        vec![asked_for(package("app@2.0.0", &[]))],
        vec![upgrade()],
        Outcome::ok(&["app@3.0.0"], &["app@2.0.0"]),
    );
    // a version that is named is installed though it is older
    from(
        "a-named-older-version-is-installed",
        "updated",
        vec![first(package("app@1.0.0", &[]))],
        vec![asked_for(package("app@2.0.0", &[]))],
        vec![install("app@1.0.0")],
        Outcome::ok(&["app@1.0.0"], &["app@2.0.0"]),
    );
    from(
        "what-no-repository-has-and-is-frozen",
        "updated",
        vec![first(package("app@1.0.0", &[]))],
        vec![frozen(package("app@2.0.0", &[]))],
        vec![upgrade()],
        Outcome::ok(&[], &[]),
    );
    from(
        "what-no-repository-has-under-installed",
        "installed",
        vec![first(package("app@1.0.0", &[]))],
        vec![asked_for(package("app@2.0.0", &[]))],
        vec![install("app")],
        Outcome::ok(&[], &[]),
    );

    // --- the limit ---

    out.push(Case {
        name: "a-search-that-is-stopped".to_string(),
        host: "linux-arm64".to_string(),
        pool: vec![
            first(package("app@1.0.0", &[])),
            first(package("app@2.0.0", &[])),
        ],
        installed: vec![],
        jobs: vec![install("app")],
        policy: "updated".to_string(),
        limit: Some(0),
        exact: false,
        expect: Outcome::err("too-hard"),
    });
    out.push(Case {
        name: "a-search-within-its-limit".to_string(),
        host: "linux-arm64".to_string(),
        pool: vec![
            first(package("app@1.0.0", &[])),
            first(package("app@2.0.0", &[])),
        ],
        installed: vec![],
        jobs: vec![install("app")],
        policy: "updated".to_string(),
        limit: Some(1),
        exact: false,
        expect: Outcome::ok(&["app@2.0.0"], &[]),
    });

    // --- only what is asked for is to be there ---

    let mut exact = |name: &str,
                     policy: &str,
                     pool: Vec<String>,
                     installed: Vec<Held>,
                     jobs: Vec<Asked>,
                     expect: Outcome| {
        out.push(Case {
            name: name.to_string(),
            host: "linux-arm64".to_string(),
            pool: pool.into_iter().map(first).collect(),
            installed,
            jobs,
            policy: policy.to_string(),
            limit: None,
            exact: true,
            expect,
        });
    };
    // what nothing asked for needs is removed, whether it was asked for
    // once or not
    exact(
        "exactly-what-is-asked-for-and-what-it-needs",
        "installed",
        vec![
            package("app@1.0.0", &["depends lib"]),
            package("lib@1.0.0", &[]),
            package("other@1.0.0", &[]),
            package("left@1.0.0", &[]),
        ],
        vec![
            asked_for(package("app@1.0.0", &["depends lib"])),
            held(package("lib@1.0.0", &[])),
            asked_for(package("other@1.0.0", &[])),
            held(package("left@1.0.0", &[])),
        ],
        vec![install("app")],
        Outcome::ok(&[], &["left@1.0.0", "other@1.0.0"]),
    );
    // what is installed and needed stays at its version
    exact(
        "exactly-and-what-is-needed-is-not-updated",
        "installed",
        vec![
            package("app@1.0.0", &["depends lib"]),
            package("lib@1.0.0", &[]),
            package("lib@2.0.0", &[]),
        ],
        vec![held(package("lib@1.0.0", &[]))],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0"], &[]),
    );
    exact(
        "exactly-and-what-is-asked-for-is-not-updated",
        "installed",
        vec![package("app@1.0.0", &[]), package("app@2.0.0", &[])],
        vec![asked_for(package("app@1.0.0", &[]))],
        vec![install("app")],
        Outcome::ok(&[], &[]),
    );
    exact(
        "exactly-another-version",
        "installed",
        vec![package("app@1.0.0", &[]), package("app@2.0.0", &[])],
        vec![asked_for(package("app@1.0.0", &[]))],
        vec![install("app@2.0.0")],
        Outcome::ok(&["app@2.0.0"], &["app@1.0.0"]),
    );
    // the policy is still the policy
    exact(
        "exactly-under-updated",
        "updated",
        vec![package("app@1.0.0", &[]), package("app@2.0.0", &[])],
        vec![asked_for(package("app@1.0.0", &[]))],
        vec![install("app")],
        Outcome::ok(&["app@2.0.0"], &["app@1.0.0"]),
    );
    // what is installed does not stand in the way of what is asked for:
    // without this, the same is unsolvable
    exact(
        "exactly-what-conflicts-with-what-goes",
        "installed",
        vec![
            package("app@1.0.0", &["conflicts other"]),
            package("other@1.0.0", &[]),
        ],
        vec![asked_for(package("other@1.0.0", &[]))],
        vec![install("app")],
        Outcome::ok(&["app@1.0.0"], &["other@1.0.0"]),
    );
    exact(
        "exactly-nothing",
        "installed",
        vec![
            package("app@1.0.0", &["depends lib"]),
            package("lib@1.0.0", &[]),
        ],
        vec![
            asked_for(package("app@1.0.0", &["depends lib"])),
            held(package("lib@1.0.0", &[])),
        ],
        vec![],
        Outcome::ok(&[], &["app@1.0.0", "lib@1.0.0"]),
    );
    // a frozen package stays, with what it needs
    exact(
        "exactly-and-a-frozen-package-stays",
        "installed",
        vec![
            package("tool@1.0.0", &["depends lib"]),
            package("lib@1.0.0", &[]),
            package("other@1.0.0", &[]),
        ],
        vec![
            frozen(package("tool@1.0.0", &["depends lib"])),
            held(package("lib@1.0.0", &[])),
            asked_for(package("other@1.0.0", &[])),
        ],
        vec![],
        Outcome::ok(&[], &["other@1.0.0"]),
    );
    exact(
        "exactly-what-conflicts-with-a-frozen-package",
        "installed",
        vec![
            package("app@1.0.0", &["conflicts other"]),
            package("other@1.0.0", &[]),
        ],
        vec![frozen(package("other@1.0.0", &[]))],
        vec![install("app")],
        Outcome::unsolvable(&[
            job(0),
            is_frozen("other@1.0.0"),
            conflict("app@1.0.0", "other@1.0.0"),
        ]),
    );

    out
}

vector_tests!("testdata/vectors/solve.json", Layout::Pretty);

#[test]
fn what_is_installed_is_a_build_and_has_an_id() {
    let whole = Header::from_json(package("app@1.0.0", &[]).as_bytes()).unwrap();
    let installed = Installed::new(whole.clone(), false, true).unwrap();
    assert_eq!(installed.id(), whole.id().unwrap());
    assert_eq!(installed.header(), &whole);

    // a release, which no build time says which build of, is not installed
    let mut release = whole;
    release.version = release.version.release();
    assert!(Installed::new(release, false, true).is_err());
}

#[test]
fn what_cannot_be_solved_is_said_in_words() {
    let host: Platform = "linux-arm64".parse().unwrap();
    let header = |short: &str, needs: &[&str]| {
        Header::from_json(package_on("linux-arm64", short, needs).as_bytes()).unwrap()
    };
    let install = |text: &str| {
        let request: Request = text.parse().unwrap();
        let name = request.reference.package_name().unwrap();
        Job::Install(request.requirement(name))
    };

    // nothing has the name: the job is said as what it asks, and not by its place
    let pool = Pool::new(host).unwrap();
    let error = solve::solve(
        &pool,
        &[],
        &[install("a.example/ghost")],
        &Options::default(),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "cannot resolve dependencies: a.example/ghost was requested for install, but no available package satisfies that"
    );
    // the form a program reads is as it was
    let Error::Unsolvable { reasons, .. } = &error else {
        panic!("{error}")
    };
    assert_eq!(reasons[0].to_string(), "job 0");

    // what it needs is not there: both are said
    let mut pool = Pool::new(host).unwrap();
    pool.add(header("app@1.0.0", &["depends lib GTE 2.0.0"]), 0)
        .unwrap();
    let said = solve::solve(&pool, &[], &[install("a.example/app")], &Options::default())
        .unwrap_err()
        .to_string();
    assert!(
        said.contains("a.example/app was requested for install"),
        "{said}"
    );
    assert!(said.contains("requires a.example/lib GTE 2.0.0"), "{said}");
    assert!(!said.contains("job 0"), "{said}");
}
