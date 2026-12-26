//! The releases of a package against the rules in `Design.md`: the builds of
//! one release taken together, how each release stands to what is installed,
//! and what an update would move to.
//!
//! The cases are the cross-implementation test vectors. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test --test releases -- --ignored regenerate_vectors

#![cfg(feature = "engine")]

mod common;

use orbital::{
    Header, Id, Metadata, PackageName, Version,
    engine::{PackageChange, Query, Releases},
    solve::Installed,
    tree::Operation,
};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};

/// The package every case is of.
const NAME: &str = "a.example/app";
/// The build times of the cases, the oldest first.
const T1: &str = "20261221T093000Z";
const T2: &str = "20261222T093000Z";
const T3: &str = "20261223T093000Z";

/// The package that is installed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Held {
    /// Its id.
    id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    frozen: bool,
}

/// A release, as it is listed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Listed {
    /// The release: a version without a build time.
    version: String,
    /// The id of its preferred build.
    preferred: String,
    /// The ids of its builds, in order.
    builds: Vec<String>,
    /// `installed`, `newer` or `older`, or nothing where nothing is
    /// installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    standing: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// The releases, in order.
    releases: Vec<Listed>,
    /// The release that is installed, the newest release, and the release
    /// an update would move to: each a version without a build time.
    installed: Option<String>,
    newest: Option<String>,
    update: Option<String>,
    /// The id of the build an update would move to.
    update_build: Option<String>,
    /// For each version of `find`, in order, the release it names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    find: Vec<Option<String>>,
    /// For each version of `at_least`, in order, the newest release that is
    /// at least it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    newest_at_least: Vec<Option<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// The name the releases are of.
    package: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    installed: Option<Held>,
    /// The ids of the packages there are to install, the best first: the
    /// order a pool gives its candidates in.
    candidates: Vec<String>,
    /// Versions to find the release of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    find: Vec<String>,
    /// Versions to find the newest release that is at least.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    at_least: Vec<String>,
    expect: Outcome,
}

/// The header of the build `id`, for every platform, that says nothing else.
fn header(id: &str) -> Header {
    let id: Id = id.parse().unwrap();
    Header {
        name: id.name().name.clone(),
        version: id.version().clone(),
        publisher: id.name().publisher.clone(),
        originator: None,
        license: None,
        arch: "all".parse().unwrap(),
        os: "all".parse().unwrap(),
        summary: String::new(),
        description: String::new(),
        requirements: Vec::new(),
        metadata: Metadata::new(),
    }
}

impl Case {
    fn run(&self) -> Outcome {
        let name: PackageName = self.package.parse().unwrap();
        let installed = self
            .installed
            .as_ref()
            .map(|held| Installed::new(header(&held.id), held.frozen, true).unwrap());
        let candidates: Vec<Header> = self.candidates.iter().map(|id| header(id)).collect();
        let releases = Releases::of(name, installed.as_ref(), &candidates).unwrap();
        let id = |header: &Header| header.id().unwrap().to_string();
        let version = |release: Option<&orbital::engine::Release>| {
            release.map(|release| release.version().to_string())
        };
        Outcome {
            releases: releases
                .iter()
                .map(|release| Listed {
                    version: release.version().to_string(),
                    preferred: id(release.preferred()),
                    builds: release.builds().iter().map(id).collect(),
                    standing: release.standing().map(|standing| standing.to_string()),
                })
                .collect(),
            installed: version(releases.installed()),
            newest: version(releases.newest()),
            update: version(releases.update()),
            update_build: releases.update_build().map(ToString::to_string),
            find: self
                .find
                .iter()
                .map(|text| version(releases.find(&text.parse().unwrap())))
                .collect(),
            newest_at_least: self
                .at_least
                .iter()
                .map(|text| version(releases.newest_at_least(&text.parse().unwrap())))
                .collect(),
        }
    }
}

// --- writing a case ---

/// An id written short: `1.0.0` built at `time` is `a.example/app@1.0.0_time`.
fn id(release: &str, time: &str) -> String {
    format!("{NAME}@{release}_{time}")
}

fn ids(short: &[(&str, &str)]) -> Vec<String> {
    short
        .iter()
        .map(|(release, time)| id(release, time))
        .collect()
}

fn held(release: &str, time: &str) -> Option<Held> {
    Some(Held {
        id: id(release, time),
        frozen: false,
    })
}

fn frozen(release: &str, time: &str) -> Option<Held> {
    Some(Held {
        id: id(release, time),
        frozen: true,
    })
}

/// A release as it is listed: its preferred build is at `newest`, and its
/// builds are at `builds`, in order.
fn listed(release: &str, preferred: &str, builds: &[&str], standing: Option<&str>) -> Listed {
    Listed {
        version: release.to_string(),
        preferred: id(release, preferred),
        builds: builds.iter().map(|time| id(release, time)).collect(),
        standing: standing.map(ToString::to_string),
    }
}

fn some(text: &str) -> Option<String> {
    Some(text.to_string())
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    let mut add =
        |name: &str, installed: Option<Held>, candidates: Vec<String>, expect: Outcome| {
            out.push(Case {
                name: name.to_string(),
                package: NAME.to_string(),
                installed,
                candidates,
                find: Vec::new(),
                at_least: Vec::new(),
                expect,
            });
        };

    // nothing is installed: no release has a standing, and there is no update
    add(
        "nothing-is-installed",
        None,
        ids(&[("2.0.0", T1), ("1.0.0", T1)]),
        Outcome {
            releases: vec![
                listed("2.0.0", T1, &[T1], None),
                listed("1.0.0", T1, &[T1], None),
            ],
            installed: None,
            newest: some("2.0.0"),
            update: None,
            update_build: None,
            find: vec![],
            newest_at_least: vec![],
        },
    );
    // nothing is installed and there is nothing to install
    add(
        "nothing-at-all",
        None,
        vec![],
        Outcome {
            releases: vec![],
            installed: None,
            newest: None,
            update: None,
            update_build: None,
            find: vec![],
            newest_at_least: vec![],
        },
    );
    // three builds of one release are one release, the newest build first
    add(
        "the-builds-of-a-release-are-one-release",
        None,
        ids(&[("1.0.0", T3), ("1.0.0", T2), ("1.0.0", T1)]),
        Outcome {
            releases: vec![listed("1.0.0", T3, &[T3, T2, T1], None)],
            installed: None,
            newest: some("1.0.0"),
            update: None,
            update_build: None,
            find: vec![],
            newest_at_least: vec![],
        },
    );
    // the installed build is listed though no repository has it, and where
    // no repository has its release, it is that release's preferred build
    add(
        "the-installed-build-is-in-no-repository",
        held("1.5.0", T1),
        ids(&[("2.0.0", T1), ("1.0.0", T1)]),
        Outcome {
            releases: vec![
                listed("2.0.0", T1, &[T1], Some("newer")),
                listed("1.5.0", T1, &[T1], Some("installed")),
                listed("1.0.0", T1, &[T1], Some("older")),
            ],
            installed: some("1.5.0"),
            newest: some("2.0.0"),
            update: some("2.0.0"),
            update_build: Some(id("2.0.0", T1)),
            find: vec![],
            newest_at_least: vec![],
        },
    );
    // a build of the installed release that no repository has, beside builds
    // of it that one has: it is among them once, and the preferred build is
    // a repository's
    add(
        "the-installed-build-beside-a-repositorys",
        held("1.0.0", T3),
        ids(&[("1.0.0", T2), ("1.0.0", T1)]),
        Outcome {
            releases: vec![listed("1.0.0", T2, &[T3, T2, T1], Some("installed"))],
            installed: some("1.0.0"),
            newest: some("1.0.0"),
            // all there is to install was built before the installed
            // build: an update does not move a package back
            update: None,
            update_build: None,
            find: vec![],
            newest_at_least: vec![],
        },
    );
    // only older releases are to be had, and the installed one is in no
    // repository: it stays, and there is no update
    add(
        "only-older-releases-are-no-update",
        held("2.0.0", T1),
        ids(&[("1.5.0", T2), ("1.0.0", T1)]),
        Outcome {
            releases: vec![
                listed("2.0.0", T1, &[T1], Some("installed")),
                listed("1.5.0", T2, &[T2], Some("older")),
                listed("1.0.0", T1, &[T1], Some("older")),
            ],
            installed: some("2.0.0"),
            newest: some("2.0.0"),
            update: None,
            update_build: None,
            find: vec![],
            newest_at_least: vec![],
        },
    );
    // the first repository has only what is older, and a later one has what
    // is newer: there is no update, since a later repository does not pass
    // the first
    add(
        "no-update-where-the-first-repository-has-only-what-is-older",
        held("2.0.0", T1),
        ids(&[("1.0.0", T1), ("3.0.0", T1), ("2.0.0", T1)]),
        Outcome {
            releases: vec![
                listed("3.0.0", T1, &[T1], Some("newer")),
                listed("2.0.0", T1, &[T1], Some("installed")),
                listed("1.0.0", T1, &[T1], Some("older")),
            ],
            installed: some("2.0.0"),
            newest: some("3.0.0"),
            update: None,
            update_build: None,
            find: vec![],
            newest_at_least: vec![],
        },
    );
    // the installed build is the best there is: no update, and it is listed
    // once though it is installed and in a repository
    add(
        "the-installed-is-the-newest",
        held("2.0.0", T1),
        ids(&[("2.0.0", T1), ("1.0.0", T1)]),
        Outcome {
            releases: vec![
                listed("2.0.0", T1, &[T1], Some("installed")),
                listed("1.0.0", T1, &[T1], Some("older")),
            ],
            installed: some("2.0.0"),
            newest: some("2.0.0"),
            update: None,
            update_build: None,
            find: vec![],
            newest_at_least: vec![],
        },
    );
    // a newer build of the installed release is an update, and the release
    // an update moves to is the installed one
    add(
        "a-newer-build-of-the-installed-release",
        held("1.0.0", T1),
        ids(&[("1.0.0", T2), ("1.0.0", T1)]),
        Outcome {
            releases: vec![listed("1.0.0", T2, &[T2, T1], Some("installed"))],
            installed: some("1.0.0"),
            newest: some("1.0.0"),
            update: some("1.0.0"),
            update_build: Some(id("1.0.0", T2)),
            find: vec![],
            newest_at_least: vec![],
        },
    );
    add(
        "a-newer-release",
        held("1.0.0", T1),
        ids(&[("2.0.0", T2), ("2.0.0", T1), ("1.0.0", T1)]),
        Outcome {
            releases: vec![
                listed("2.0.0", T2, &[T2, T1], Some("newer")),
                listed("1.0.0", T1, &[T1], Some("installed")),
            ],
            installed: some("1.0.0"),
            newest: some("2.0.0"),
            update: some("2.0.0"),
            update_build: Some(id("2.0.0", T2)),
            find: vec![],
            newest_at_least: vec![],
        },
    );
    // a frozen package has no update, and the releases stand as they do
    add(
        "a-frozen-package-has-no-update",
        frozen("1.0.0", T1),
        ids(&[("2.0.0", T1), ("1.0.0", T2), ("1.0.0", T1)]),
        Outcome {
            releases: vec![
                listed("2.0.0", T1, &[T1], Some("newer")),
                listed("1.0.0", T2, &[T2, T1], Some("installed")),
            ],
            installed: some("1.0.0"),
            newest: some("2.0.0"),
            update: None,
            update_build: None,
            find: vec![],
            newest_at_least: vec![],
        },
    );
    // a pre-release comes before its release and after the release before,
    // and pre-releases are in their own order
    add(
        "pre-releases-are-in-version-order",
        held("2.0.0-rc.1", T1),
        ids(&[
            ("2.0.0", T1),
            ("2.0.0-rc.10", T1),
            ("2.0.0-rc.2", T1),
            ("2.0.0-rc.1", T1),
            ("2.0.0-beta", T1),
            ("1.9.0", T1),
        ]),
        Outcome {
            releases: vec![
                listed("2.0.0", T1, &[T1], Some("newer")),
                listed("2.0.0-rc.10", T1, &[T1], Some("newer")),
                listed("2.0.0-rc.2", T1, &[T1], Some("newer")),
                listed("2.0.0-rc.1", T1, &[T1], Some("installed")),
                listed("2.0.0-beta", T1, &[T1], Some("older")),
                listed("1.9.0", T1, &[T1], Some("older")),
            ],
            installed: some("2.0.0-rc.1"),
            newest: some("2.0.0"),
            update: some("2.0.0"),
            update_build: Some(id("2.0.0", T1)),
            find: vec![],
            newest_at_least: vec![],
        },
    );
    // a pre-release is the newest release where nothing comes after it
    add(
        "a-pre-release-is-the-newest",
        held("1.0.0", T1),
        ids(&[("2.0.0-rc.1", T1), ("1.0.0", T1)]),
        Outcome {
            releases: vec![
                listed("2.0.0-rc.1", T1, &[T1], Some("newer")),
                listed("1.0.0", T1, &[T1], Some("installed")),
            ],
            installed: some("1.0.0"),
            newest: some("2.0.0-rc.1"),
            update: some("2.0.0-rc.1"),
            update_build: Some(id("2.0.0-rc.1", T1)),
            find: vec![],
            newest_at_least: vec![],
        },
    );
    // The first repository's build comes first among the candidates though
    // the second's was built later: it is the preferred build, and the
    // builds are still listed the newest first. The installed build is the
    // best there is, so the later one of the second repository is no update.
    add(
        "a-later-repository-has-a-newer-build",
        held("1.0.0", T1),
        ids(&[("1.0.0", T1), ("1.0.0", T2)]),
        Outcome {
            releases: vec![listed("1.0.0", T1, &[T2, T1], Some("installed"))],
            installed: some("1.0.0"),
            newest: some("1.0.0"),
            update: None,
            update_build: None,
            find: vec![],
            newest_at_least: vec![],
        },
    );
    // The first repository has an older release than a later one: an update
    // moves to the first's, which is the best there is, and the newest
    // release is still the later repository's.
    add(
        "a-later-repository-has-a-newer-release",
        held("1.0.0", T1),
        ids(&[("1.5.0", T1), ("1.0.0", T1), ("2.0.0", T1)]),
        Outcome {
            releases: vec![
                listed("2.0.0", T1, &[T1], Some("newer")),
                listed("1.5.0", T1, &[T1], Some("newer")),
                listed("1.0.0", T1, &[T1], Some("installed")),
            ],
            installed: some("1.0.0"),
            newest: some("2.0.0"),
            update: some("1.5.0"),
            update_build: Some(id("1.5.0", T1)),
            find: vec![],
            newest_at_least: vec![],
        },
    );

    // --- a release by a version that is typed ---

    out.push(Case {
        name: "a-release-is-found-by-a-version".to_string(),
        package: NAME.to_string(),
        installed: None,
        candidates: ids(&[
            ("2.0.0", T1),
            ("2.0.0-rc.1", T1),
            ("1.0.0", T2),
            ("1.0.0", T1),
        ]),
        find: vec![
            // without a build time, the release it is
            "1.0.0".to_string(),
            "2.0.0-rc.1".to_string(),
            "3.0.0".to_string(),
            // a release is not its pre-release
            "1.0.0-rc.1".to_string(),
            // with a build time, the release that has that build
            format!("1.0.0_{T1}"),
            format!("1.0.0_{T2}"),
            format!("1.0.0_{T3}"),
            format!("2.0.0_{T2}"),
        ],
        at_least: Vec::new(),
        expect: Outcome {
            releases: vec![
                listed("2.0.0", T1, &[T1], None),
                listed("2.0.0-rc.1", T1, &[T1], None),
                listed("1.0.0", T2, &[T2, T1], None),
            ],
            installed: None,
            newest: some("2.0.0"),
            update: None,
            update_build: None,
            find: vec![
                some("1.0.0"),
                some("2.0.0-rc.1"),
                None,
                None,
                some("1.0.0"),
                some("1.0.0"),
                None,
                None,
            ],
            newest_at_least: vec![],
        },
    });
    // by major, minor and patch alone: a pre-release of 2.0.0 is at least
    // 2.0.0, and a minimum's own pre-release is not looked at
    out.push(Case {
        name: "the-newest-release-that-is-at-least-a-version".to_string(),
        package: NAME.to_string(),
        installed: None,
        candidates: ids(&[("2.0.0-rc.1", T1), ("1.5.0", T1), ("1.0.0", T1)]),
        find: Vec::new(),
        at_least: vec![
            "1.0.0".to_string(),
            "1.5.0".to_string(),
            "1.5.1".to_string(),
            "2.0.0".to_string(),
            "2.0.0-rc.2".to_string(),
            "2.0.1".to_string(),
            format!("2.0.0_{T3}"),
        ],
        expect: Outcome {
            releases: vec![
                listed("2.0.0-rc.1", T1, &[T1], None),
                listed("1.5.0", T1, &[T1], None),
                listed("1.0.0", T1, &[T1], None),
            ],
            installed: None,
            newest: some("2.0.0-rc.1"),
            update: None,
            update_build: None,
            find: vec![],
            newest_at_least: vec![
                some("2.0.0-rc.1"),
                some("2.0.0-rc.1"),
                some("2.0.0-rc.1"),
                some("2.0.0-rc.1"),
                some("2.0.0-rc.1"),
                None,
                some("2.0.0-rc.1"),
            ],
        },
    });
    // the highest is given, and one below the minimum is not
    out.push(Case {
        name: "at-least-passes-over-what-is-below".to_string(),
        package: NAME.to_string(),
        installed: held("1.0.0", T1),
        candidates: ids(&[("1.2.0", T1), ("1.1.0", T1), ("1.0.0", T1)]),
        find: Vec::new(),
        at_least: vec![
            "1.1.0".to_string(),
            "1.2.0".to_string(),
            "1.3.0".to_string(),
            "0.1.0".to_string(),
        ],
        expect: Outcome {
            releases: vec![
                listed("1.2.0", T1, &[T1], Some("newer")),
                listed("1.1.0", T1, &[T1], Some("newer")),
                listed("1.0.0", T1, &[T1], Some("installed")),
            ],
            installed: some("1.0.0"),
            newest: some("1.2.0"),
            update: some("1.2.0"),
            update_build: Some(id("1.2.0", T1)),
            find: vec![],
            newest_at_least: vec![some("1.2.0"), some("1.2.0"), None, some("1.2.0")],
        },
    });

    out
}

vector_tests!("testdata/vectors/releases.json", Layout::Pretty);

#[test]
fn a_release_says_what_it_is() {
    let installed = Installed::new(header(&id("1.0.0", T1)), true, true).unwrap();
    let candidates = [header(&id("1.0.0", T2)), header(&id("1.0.0", T1))];
    let releases = Releases::of(NAME.parse().unwrap(), Some(&installed), &candidates).unwrap();
    assert_eq!(releases.name().to_string(), NAME);
    assert_eq!(releases.as_slice().len(), 1);
    assert!(!releases.is_empty());
    let release = releases.installed().unwrap();
    assert!(release.is_installed());
    assert_eq!(release.version(), &"1.0.0".parse::<Version>().unwrap());
    assert!(!release.version().is_build());
    assert_eq!(release.built_at().to_string(), T2);
    // the installed build says that it is frozen
    assert!(releases.installed_build().unwrap().frozen);
    assert_eq!(
        releases.installed_build().unwrap().id().to_string(),
        id("1.0.0", T1)
    );
    assert_eq!((&releases).into_iter().count(), 1);
}

fn operation(short: &str, install: bool) -> Operation {
    let (name, version) = short.split_once('@').unwrap();
    let id: Id = format!("a.example/{name}@{version}").parse().unwrap();
    match install {
        true => Operation::install(id, true),
        false => Operation::remove(id),
    }
}

#[test]
fn operations_are_folded_into_what_is_done_to_each_package() {
    let old = format!("1.0.0_{T1}");
    let new = format!("2.0.0_{T1}");
    let rebuilt = format!("1.0.0_{T2}");
    let operations = [
        // in the order a proposal has them: what comes, and then what goes
        operation(&format!("lib@{new}"), true),
        operation(&format!("tool@{rebuilt}"), true),
        operation(&format!("new@{old}"), true),
        operation(&format!("down@{old}"), true),
        operation(&format!("tool@{old}"), false),
        operation(&format!("lib@{old}"), false),
        operation(&format!("gone@{old}"), false),
        operation(&format!("down@{new}"), false),
    ];
    let changes = PackageChange::of(&operations);
    let said: Vec<String> = changes
        .iter()
        .map(|change| {
            let version = |version: Option<&Version>| match version {
                Some(version) => version.to_string(),
                None => "-".to_string(),
            };
            let kind = match (change.is_install(), change.is_removal(), change.is_change()) {
                (true, false, false) => "install",
                (false, true, false) => "removal",
                (false, false, true) => "change",
                other => panic!("{other:?}"),
            };
            format!(
                "{} {} {} {kind}",
                change.name().name,
                version(change.from()),
                version(change.to())
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            format!("down {new} {old} change"),
            format!("gone {old} - removal"),
            format!("lib {old} {new} change"),
            format!("new - {old} install"),
            format!("tool {old} {rebuilt} change"),
        ]
    );
    assert!(PackageChange::of(&[]).is_empty());
}

#[test]
fn a_query_is_matched_against_a_header() {
    let mut plugin = header(&id("1.0.0", T1));
    plugin.summary = "Manages AWS resources".to_string();
    plugin.description = "A plugin for the Formae engine.\nIt talks to S3.".to_string();
    plugin.metadata = Metadata::from([
        (
            "formae".to_string(),
            [
                ("kind".to_string(), "plugin".to_string()),
                ("api".to_string(), "2".to_string()),
            ]
            .into(),
        ),
        (
            "other".to_string(),
            [("kind".to_string(), "tool".to_string())].into(),
        ),
    ]);
    let plain = header(&id("1.0.0", T1));

    // a query with nothing in it matches everything
    assert!(Query::new().matches(&plugin));
    assert!(Query::default().matches(&plain));

    // the value at a key of a namespace is one of those given, as written
    let kind = |values: &[&str]| Query::new().metadata("formae", "kind", values);
    assert!(kind(&["plugin"]).matches(&plugin));
    assert!(kind(&["tool", "plugin"]).matches(&plugin));
    assert!(!kind(&["tool"]).matches(&plugin));
    assert!(!kind(&["Plugin"]).matches(&plugin));
    assert!(!kind(&[]).matches(&plugin));
    assert!(!kind(&["plugin"]).matches(&plain));
    // another namespace's key is another key
    assert!(
        !Query::new()
            .metadata("formae", "missing", &["plugin"])
            .matches(&plugin)
    );
    assert!(
        Query::new()
            .metadata("other", "kind", &["tool"])
            .matches(&plugin)
    );
    // every condition has to hold
    assert!(
        kind(&["plugin"])
            .metadata("formae", "api", &["1", "2"])
            .matches(&plugin)
    );
    assert!(
        !kind(&["plugin"])
            .metadata("formae", "api", &["3"])
            .matches(&plugin)
    );

    // text is found in the name, the summary and the description, whatever
    // the case of the letters
    for text in ["APP", "a.example/app", "aws", "formae ENGINE", "s3", ""] {
        assert!(Query::new().text(text).matches(&plugin), "{text}");
    }
    assert!(!Query::new().text("azure").matches(&plugin));
    assert!(!Query::new().text("aws").matches(&plain));
    // and with the rest
    assert!(kind(&["plugin"]).text("aws").matches(&plugin));
    assert!(!kind(&["tool"]).text("aws").matches(&plugin));
    assert!(!kind(&["plugin"]).text("azure").matches(&plugin));
    assert!(!Query::new().text("aws").text("azure").matches(&plugin));
    assert!(Query::new().text("aws").text("S3").matches(&plugin));

    // it is a plain value
    let query = kind(&["plugin"]).text("aws");
    assert_eq!(query.clone(), query);
}
