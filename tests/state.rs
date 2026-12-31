//! A tree's database against the rules in `Design.md`: what is installed,
//! and the paths that two packages cannot both have.
//!
//! The cases are the cross-implementation test vectors. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(feature = "tree")]

mod common;

use orbital::{
    Manifest, PackageName, Requirement,
    solve::{Dependents, Job, Policy},
    tree::{Access, Change, Operation, State, Transaction, TrustEntry},
};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};

const BUILT: &str = "20261221T093000Z";
const DIGEST: &str = "sha512:cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e";
/// The transaction that installs, unless a step says another.
const TX: &str = "3NnzQ7g1lKPBDW6SDpUWZGSOIGd";
const LATER: &str = "3NnzQ7hukquUC5KuGBoKjcxB2D9";
const LAST: &str = "3NnzQ7jnkquUC5KuGBoKjcxB2D9";

/// One thing that is done.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    /// - `record`: `manifest` is installed, `requested` or not, by the
    ///   transaction `by`.
    /// - `forget`: `package` is taken out.
    /// - `freeze`, `thaw`, `ask`, `unask`: of `package`.
    /// - `owners`: who has something at `path`.
    /// - `clashes`: the paths the packages `manifests` cannot have, with
    ///   `leaving` removed.
    /// - `needs`: whether a package apart from those of `leaving` has
    ///   something at `path` or beneath it.
    /// - `begin`: the transaction `by` begins, with `jobs`, `policy`,
    ///   `operations` and, if it reverses one, `reverses`. A job is
    ///   `install <requirement as JSON>`, `remove <name>`,
    ///   `remove-with-dependents <name>`, `update <name>` or `upgrade`. An
    ///   operation is `install <id>`, `install <id> asked` or `remove <id>`.
    /// - `complete`: the operation `index` of the transaction `by` is done,
    ///   with `manifest` if it installs.
    /// - `finish`, `abandon`: of the transaction `by`.
    /// - `unfinished`: which transaction is open.
    /// - `add-repo`, `update-repo`: `repo` is added to the trust list, or put
    ///   in the place of the entry of its repository.
    /// - `remove-repo`: the repository `path`, `publisher/reponame`, is
    ///   taken out of it.
    /// - `set-trust`: the trust snapshot `trust` is kept.
    /// - `trust`: the snapshot the tree has for the publisher `path`.
    op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    manifest: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    requested: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    package: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    manifests: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    leaving: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    jobs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    policy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reverses: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    operations: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repo: Option<Repo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trust: Option<String>,
}

/// An entry of the trust list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Repo {
    address: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    shorthand: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    publish: Option<String>,
    /// In order.
    channels: Vec<String>,
    priority: u32,
    prune: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    disabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fetch_credential: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    publish_credential: Option<String>,
}

impl Repo {
    fn entry(&self) -> orbital::Result<TrustEntry> {
        let mut channels = std::collections::BTreeSet::new();
        for channel in &self.channels {
            channels.insert(channel.parse()?);
        }
        Ok(TrustEntry {
            address: self.address.parse()?,
            shorthand: self.shorthand,
            publish: match &self.publish {
                Some(uri) => Some(uri.parse()?),
                None => None,
            },
            channels,
            priority: self.priority,
            prune: self.prune,
            enabled: !self.disabled,
            fetch_credential: self.fetch_credential.clone(),
            publish_credential: self.publish_credential.clone(),
        })
    }

    fn of(entry: &TrustEntry) -> Repo {
        Repo {
            address: entry.address.uri().to_string(),
            shorthand: entry.shorthand,
            publish: entry
                .publish
                .as_ref()
                .map(|address| address.uri().to_string()),
            channels: entry
                .channels
                .iter()
                .map(|c| c.as_str().to_string())
                .collect(),
            priority: entry.priority,
            prune: entry.prune,
            disabled: !entry.enabled,
            fetch_credential: entry.fetch_credential.clone(),
            publish_credential: entry.publish_credential.clone(),
        }
    }
}

/// A transaction as it is recorded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Logged {
    id: String,
    /// `open`, `done` or `abandoned`.
    status: String,
    policy: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reverses: Option<String>,
    /// As a step gives them.
    jobs: Vec<String>,
    /// As a step gives them, with ` frozen` after one that is frozen, and
    /// ` done` after one that is done.
    operations: Vec<String>,
}

fn job_of(text: &str) -> Job {
    let (kind, target) = text.split_once(' ').unwrap_or((text, ""));
    match kind {
        "install" => Job::Install(Requirement::from_json(target.as_bytes()).unwrap()),
        "remove" | "remove-with-dependents" => Job::Remove {
            name: target.parse().unwrap(),
            dependents: match kind {
                "remove" => Dependents::Keep,
                _ => Dependents::Remove,
            },
        },
        "update" => Job::Update(target.parse().unwrap()),
        "upgrade" => Job::Upgrade,
        other => panic!("unknown job {other}"),
    }
}

fn job_text(job: &Job) -> String {
    match job {
        Job::Install(requirement) => format!("install {}", requirement.to_json().unwrap()),
        Job::Remove {
            name,
            dependents: Dependents::Keep,
        } => format!("remove {name}"),
        Job::Remove {
            name,
            dependents: Dependents::Remove,
        } => format!("remove-with-dependents {name}"),
        Job::Update(name) => format!("update {name}"),
        Job::Upgrade => "upgrade".to_string(),
    }
}

fn operation_of(text: &str) -> orbital::Result<Operation> {
    let mut words = text.split(' ');
    let (change, package) = (words.next().unwrap(), words.next().unwrap().parse()?);
    Ok(match change {
        "install" => Operation::install(package, words.next() == Some("asked")),
        "remove" => Operation::remove(package),
        other => panic!("unknown operation {other}"),
    })
}

fn logged(transaction: &Transaction) -> Logged {
    Logged {
        id: transaction.id.to_string(),
        status: transaction.status.as_str().to_string(),
        policy: match transaction.policy {
            Policy::Updated => "updated".to_string(),
            Policy::Installed => "installed".to_string(),
        },
        reverses: transaction.reverses.map(|id| id.to_string()),
        jobs: transaction.jobs.iter().map(job_text).collect(),
        operations: transaction
            .operations
            .iter()
            .map(|operation| {
                let mut text = format!("{} {}", operation.change.as_str(), operation.package);
                for (flag, word) in [
                    (operation.requested, " asked"),
                    (operation.frozen, " frozen"),
                    (operation.done, " done"),
                ] {
                    if flag {
                        text.push_str(word);
                    }
                }
                let _ = Change::Install;
                text
            })
            .collect(),
    }
}

/// A package as it is recorded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Held {
    id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    requested: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    frozen: bool,
    by: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// What each step gave. `record` and `forget` give `ok`. `freeze`,
    /// `thaw`, `ask` and `unask` give `changed` or `same`. `owners` gives
    /// each package and what it has, `a.example/app file`, with `, `
    /// between, or `none`. `needs` gives `yes` or `no`. `clashes` gives each clash as it is written, with
    /// ` | ` between, or `none`. An error is its code.
    steps: Vec<String>,
    /// What is installed at the end, in order.
    installed: Vec<Held>,
    /// The transactions at the end, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    transactions: Vec<Logged>,
    /// The trust list at the end, in the order the repositories come.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    repositories: Vec<Repo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    steps: Vec<Step>,
    expect: Outcome,
}

impl Step {
    fn run(&self, state: &mut State) -> orbital::Result<String> {
        let package = || -> PackageName { self.package.as_deref().unwrap().parse().unwrap() };
        let flag = |changed: bool| match changed {
            true => "changed".to_string(),
            false => "same".to_string(),
        };
        Ok(match self.op.as_str() {
            "record" => {
                let manifest = Manifest::from_json(self.manifest.as_deref().unwrap().as_bytes())?;
                let by = self.by.as_deref().unwrap().parse()?;
                state.record(&manifest, self.requested, &by)?;
                "ok".to_string()
            }
            "forget" => {
                state.forget(&package())?;
                "ok".to_string()
            }
            "freeze" => flag(state.set_frozen(&package(), true)?),
            "thaw" => flag(state.set_frozen(&package(), false)?),
            "ask" => flag(state.set_requested(&package(), true)?),
            "unask" => flag(state.set_requested(&package(), false)?),
            "owners" => {
                let owners = state.owners(&self.path.as_deref().unwrap().parse()?)?;
                let listed: Vec<String> = owners
                    .iter()
                    .map(|(name, kind)| format!("{name} {kind}"))
                    .collect();
                match listed.is_empty() {
                    true => "none".to_string(),
                    false => listed.join(", "),
                }
            }
            "clashes" => {
                let mut manifests = Vec::new();
                for text in &self.manifests {
                    manifests.push(Manifest::from_json(text.as_bytes())?);
                }
                let incoming: Vec<&Manifest> = manifests.iter().collect();
                let leaving: Vec<PackageName> = self
                    .leaving
                    .iter()
                    .map(|name| name.parse().unwrap())
                    .collect();
                let clashes = state.clashes(&incoming, &leaving)?;
                let listed: Vec<String> = clashes.iter().map(ToString::to_string).collect();
                match listed.is_empty() {
                    true => "none".to_string(),
                    false => listed.join(" | "),
                }
            }
            "needs" => {
                let leaving: Vec<PackageName> = self
                    .leaving
                    .iter()
                    .map(|name| name.parse().unwrap())
                    .collect();
                match state.needs(self.path.as_deref().unwrap(), &leaving)? {
                    true => "yes".to_string(),
                    false => "no".to_string(),
                }
            }
            "begin" => {
                let jobs: Vec<Job> = self.jobs.iter().map(|job| job_of(job)).collect();
                let mut operations = Vec::new();
                for operation in &self.operations {
                    operations.push(operation_of(operation)?);
                }
                let policy = match self.policy.as_deref() {
                    Some("installed") => Policy::Installed,
                    _ => Policy::Updated,
                };
                let reverses = match &self.reverses {
                    Some(id) => Some(id.parse()?),
                    None => None,
                };
                let by = self.by.as_deref().unwrap().parse()?;
                state.begin(&by, &jobs, policy, reverses.as_ref(), &operations)?;
                "ok".to_string()
            }
            "complete" => {
                let manifest = match &self.manifest {
                    Some(text) => Some(Manifest::from_json(text.as_bytes())?),
                    None => None,
                };
                let by = self.by.as_deref().unwrap().parse()?;
                state.complete(&by, self.index.unwrap(), manifest.as_ref())?;
                "ok".to_string()
            }
            "finish" => {
                state.finish(&self.by.as_deref().unwrap().parse()?)?;
                "ok".to_string()
            }
            "abandon" => {
                state.abandon(&self.by.as_deref().unwrap().parse()?)?;
                "ok".to_string()
            }
            "add-repo" => {
                state.add_repository(&self.repo.as_ref().unwrap().entry()?)?;
                "ok".to_string()
            }
            "update-repo" => {
                state.update_repository(&self.repo.as_ref().unwrap().entry()?)?;
                "ok".to_string()
            }
            "remove-repo" => {
                let (publisher, name) = self.path.as_deref().unwrap().split_once('/').unwrap();
                let repository = orbital::repository::RepositoryName::new(
                    publisher.parse().unwrap(),
                    name.parse()?,
                );
                state.remove_repository(&repository)?;
                "ok".to_string()
            }
            "set-trust" => {
                let trust =
                    orbital::opki::DomainTrust::from_json(self.trust.as_deref().unwrap()).unwrap();
                state.set_trust(&trust)?;
                "ok".to_string()
            }
            "trust" => match state.trust(&self.path.as_deref().unwrap().parse().unwrap())? {
                Some(trust) => trust.to_json(),
                None => "none".to_string(),
            },
            "unfinished" => match state.unfinished()? {
                Some(id) => id.to_string(),
                None => "none".to_string(),
            },
            other => panic!("unknown step {other}"),
        })
    }
}

impl Case {
    fn run(&self) -> Outcome {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let mut state = State::open(&path, Access::Writable).unwrap();
        let steps = self
            .steps
            .iter()
            .map(|step| {
                step.run(&mut state)
                    .unwrap_or_else(|error| pelz::Code::code(&error).to_string())
            })
            .collect();
        // what is read is what the file holds once it is closed
        drop(state);
        let state = State::open(&path, Access::ReadOnly).unwrap();
        let installed = state
            .installed()
            .unwrap()
            .into_iter()
            .map(|package| {
                let record = state
                    .get(&package.header().package_name())
                    .unwrap()
                    .unwrap();
                assert_eq!(record.manifest.header(), package.header());
                assert_eq!(
                    (record.requested, record.frozen),
                    (package.requested, package.frozen)
                );
                Held {
                    id: package.id().to_string(),
                    requested: package.requested,
                    frozen: package.frozen,
                    by: record.installed_by.to_string(),
                }
            })
            .collect();
        let transactions = state
            .transactions()
            .unwrap()
            .into_iter()
            .map(|(id, status)| {
                let transaction = state.transaction(&id).unwrap().unwrap();
                assert_eq!(transaction.status, status);
                logged(&transaction)
            })
            .collect();
        let repositories = state.repositories().unwrap().iter().map(Repo::of).collect();
        Outcome {
            steps,
            installed,
            transactions,
            repositories,
        }
    }
}

// --- writing a case ---

fn full(name: &str) -> String {
    match name.contains('/') {
        true => name.to_string(),
        false => format!("a.example/{name}"),
    }
}

/// The manifest of the package `short`, like `app@1.0.0`, with the contents
/// written short: `d:bin` is a directory, `f:bin/app` a file, `l:bin/a` a
/// symlink.
fn manifest(short: &str, contents: &[&str]) -> String {
    let (name, version) = short.split_once('@').unwrap();
    let name: PackageName = full(name).parse().unwrap();
    let header = format!(
        r#""v":1,"name":"{}","version":"{version}_{BUILT}","publisher":"{}","arch":"arm64","os":"linux","summary":"","description":"","requirements":[],"metadata":{{}}"#,
        name.name, name.publisher
    );
    let mut actions: Vec<(String, String)> = contents
        .iter()
        .map(|short| {
            let (kind, path) = short.split_once(':').unwrap();
            let action = match kind {
                "d" => format!(r#"{{"type":"Dir","path":"{path}","owner":"root","group":"root","mode":"0755"}}"#),
                "f" => format!(r#"{{"type":"File","path":"{path}","owner":"root","group":"root","mode":"0644","digest":"{DIGEST}","offset":0,"csize":0,"size":0}}"#),
                "l" => format!(r#"{{"type":"SymLink","path":"{path}","owner":"root","group":"root","target":"x"}}"#),
                other => panic!("{other}"),
            };
            (path.to_string(), action)
        })
        .collect();
    actions.sort();
    let actions: Vec<String> = actions.into_iter().map(|(_, action)| action).collect();
    let text = format!(r#"{{{header},"actions":[{}]}}"#, actions.join(","));
    // as a manifest is written
    Manifest::from_json(text.as_bytes()).unwrap().to_json()
}

fn id(short: &str) -> String {
    let (name, version) = short.split_once('@').unwrap();
    format!("{}@{version}_{BUILT}", full(name))
}

fn record(short: &str, contents: &[&str]) -> Step {
    Step {
        op: "record".to_string(),
        manifest: Some(manifest(short, contents)),
        by: Some(TX.to_string()),
        ..Step::default()
    }
}

fn asked(mut step: Step) -> Step {
    step.requested = true;
    step
}

fn by(mut step: Step, transaction: &str) -> Step {
    step.by = Some(transaction.to_string());
    step
}

fn of(op: &str, package: &str) -> Step {
    Step {
        op: op.to_string(),
        package: Some(full(package)),
        ..Step::default()
    }
}

fn owners(path: &str) -> Step {
    Step {
        op: "owners".to_string(),
        path: Some(path.to_string()),
        ..Step::default()
    }
}

fn needs(path: &str, leaving: &[&str]) -> Step {
    Step {
        op: "needs".to_string(),
        path: Some(path.to_string()),
        leaving: leaving.iter().map(|name| full(name)).collect(),
        ..Step::default()
    }
}

fn clashes(manifests: &[String], leaving: &[&str]) -> Step {
    Step {
        op: "clashes".to_string(),
        manifests: manifests.to_vec(),
        leaving: leaving.iter().map(|name| full(name)).collect(),
        ..Step::default()
    }
}

fn held(short: &str) -> Held {
    Held {
        id: id(short),
        requested: false,
        frozen: false,
        by: TX.to_string(),
    }
}

fn case(name: &str, steps: Vec<Step>, gave: &[&str], installed: Vec<Held>) -> Case {
    Case {
        name: name.to_string(),
        steps,
        expect: Outcome {
            steps: gave.iter().map(ToString::to_string).collect(),
            installed,
            transactions: Vec::new(),
            repositories: Vec::new(),
        },
    }
}

fn listed(mut case: Case, repositories: Vec<Repo>) -> Case {
    case.expect.repositories = repositories;
    case
}

/// The entry of the repository at `address`, on the channel `stable`.
fn repo(address: &str, priority: u32) -> Repo {
    Repo {
        address: address.to_string(),
        channels: vec!["stable".to_string()],
        priority,
        ..Repo::default()
    }
}

fn trust_list(op: &str, repo: &Repo) -> Step {
    Step {
        op: op.to_string(),
        repo: Some(repo.clone()),
        ..Step::default()
    }
}

fn at(op: &str, path: &str) -> Step {
    Step {
        op: op.to_string(),
        path: Some(path.to_string()),
        ..Step::default()
    }
}

/// A trust snapshot of `publisher` with no keys, fetched at `minute` past
/// ten, as opki writes it.
fn snapshot(publisher: &str, minute: u8) -> String {
    let text = format!(
        r#"{{"domain":"{publisher}","authority":"{publisher}","roots":[],"certs":[],"fetched_at":"2026-12-22T10:{minute:02}:00Z","expires_at":"2026-12-22T10:{:02}:00Z"}}"#,
        minute + 5
    );
    orbital::opki::DomainTrust::from_json(&text)
        .unwrap()
        .to_json()
}

fn set_trust(snapshot: &str) -> Step {
    Step {
        op: "set-trust".to_string(),
        trust: Some(snapshot.to_string()),
        ..Step::default()
    }
}

fn with(mut case: Case, transactions: Vec<Logged>) -> Case {
    case.expect.transactions = transactions;
    case
}

/// The job that asks for the package `name`, of any version.
fn install(name: &str) -> String {
    let requirement = Requirement::any(full(name).parse().unwrap(), orbital::Method::Depends);
    format!("install {}", requirement.to_json().unwrap())
}

fn begin(transaction: &str, jobs: &[String], operations: &[String]) -> Step {
    Step {
        op: "begin".to_string(),
        by: Some(transaction.to_string()),
        jobs: jobs.to_vec(),
        operations: operations.to_vec(),
        ..Step::default()
    }
}

fn reversing(mut step: Step, transaction: &str) -> Step {
    step.reverses = Some(transaction.to_string());
    step
}

fn complete(transaction: &str, index: usize, manifest: Option<String>) -> Step {
    Step {
        op: "complete".to_string(),
        by: Some(transaction.to_string()),
        index: Some(index),
        manifest,
        ..Step::default()
    }
}

fn close(op: &str, transaction: &str) -> Step {
    Step {
        op: op.to_string(),
        by: Some(transaction.to_string()),
        ..Step::default()
    }
}

fn unfinished() -> Step {
    Step {
        op: "unfinished".to_string(),
        ..Step::default()
    }
}

/// The operation that installs or removes the package `short`.
fn does(change: &str, short: &str) -> String {
    format!("{change} {}", id(short))
}

fn log(transaction: &str, status: &str, jobs: &[String], operations: &[String]) -> Logged {
    Logged {
        id: transaction.to_string(),
        status: status.to_string(),
        policy: "updated".to_string(),
        reverses: None,
        jobs: jobs.to_vec(),
        operations: operations.to_vec(),
    }
}

fn cases() -> Vec<Case> {
    let mut all = package_cases();
    all.extend(trust_cases());
    all
}

fn package_cases() -> Vec<Case> {
    let app = &["d:bin", "f:bin/app"];
    vec![
        // --- what is installed ---
        case(
            "a-package-is-recorded",
            vec![
                asked(record("app@1.0.0", app)),
                owners("bin/app"),
                owners("bin"),
                owners("lib"),
            ],
            &["ok", "a.example/app file", "a.example/app dir", "none"],
            vec![Held {
                requested: true,
                ..held("app@1.0.0")
            }],
        ),
        case(
            "packages-are-in-the-order-of-their-names",
            vec![
                record("b.example/app@1.0.0", &[]),
                record("zeta@1.0.0", &[]),
                record("app@1.0.0", &[]),
            ],
            &["ok", "ok", "ok"],
            vec![
                held("app@1.0.0"),
                held("zeta@1.0.0"),
                held("b.example/app@1.0.0"),
            ],
        ),
        case(
            "two-publishers-packages-of-one-name",
            vec![
                record("app@1.0.0", &["f:bin/a"]),
                record("b.example/app@2.0.0", &["f:bin/b"]),
                owners("bin/a"),
                owners("bin/b"),
            ],
            &["ok", "ok", "a.example/app file", "b.example/app file"],
            vec![held("app@1.0.0"), held("b.example/app@2.0.0")],
        ),
        case(
            "another-version-takes-the-place-of-the-one-recorded",
            vec![
                asked(record("app@1.0.0", &["f:bin/old", "f:bin/app"])),
                by(record("app@2.0.0", &["f:bin/app", "f:bin/new"]), LATER),
                owners("bin/old"),
                owners("bin/new"),
            ],
            &["ok", "ok", "none", "a.example/app file"],
            // asked for or not is as the later one says
            vec![Held {
                by: LATER.to_string(),
                ..held("app@2.0.0")
            }],
        ),
        case(
            "a-frozen-package-that-is-replaced-stays-frozen",
            vec![
                record("app@1.0.0", app),
                of("freeze", "app"),
                record("app@2.0.0", app),
            ],
            &["ok", "changed", "ok"],
            vec![Held {
                frozen: true,
                ..held("app@2.0.0")
            }],
        ),
        case(
            "a-package-is-forgotten-with-its-paths",
            vec![
                record("app@1.0.0", app),
                record("lib@1.0.0", &["d:bin", "f:bin/lib"]),
                of("forget", "app"),
                owners("bin/app"),
                owners("bin"),
                of("forget", "app"),
            ],
            &[
                "ok",
                "ok",
                "ok",
                "none",
                "a.example/lib dir",
                "not-installed",
            ],
            vec![held("lib@1.0.0")],
        ),
        case(
            "freezing-and-thawing",
            vec![
                record("app@1.0.0", app),
                of("freeze", "app"),
                of("freeze", "app"),
                of("thaw", "app"),
                of("thaw", "app"),
                of("freeze", "app"),
                // only what is installed is frozen
                of("freeze", "lib"),
                of("thaw", "lib"),
            ],
            &[
                "ok",
                "changed",
                "same",
                "changed",
                "same",
                "changed",
                "not-installed",
                "not-installed",
            ],
            vec![Held {
                frozen: true,
                ..held("app@1.0.0")
            }],
        ),
        case(
            "asked-for-or-brought-in",
            vec![
                record("app@1.0.0", app),
                of("ask", "app"),
                of("ask", "app"),
                asked(record("lib@1.0.0", &[])),
                of("unask", "lib"),
                of("ask", "none"),
            ],
            &["ok", "changed", "same", "ok", "changed", "not-installed"],
            vec![
                Held {
                    requested: true,
                    ..held("app@1.0.0")
                },
                held("lib@1.0.0"),
            ],
        ),
        case(
            "a-directory-that-two-packages-have",
            vec![
                record("app@1.0.0", &["d:share", "f:share/a"]),
                record("lib@1.0.0", &["d:share", "f:share/b"]),
                owners("share"),
            ],
            &["ok", "ok", "a.example/app dir, a.example/lib dir"],
            vec![held("app@1.0.0"), held("lib@1.0.0")],
        ),
        // --- paths that two packages cannot both have ---
        case(
            "two-that-are-coming-have-one-file",
            vec![clashes(
                &[
                    manifest("app@1.0.0", &["f:bin/tool"]),
                    manifest("lib@1.0.0", &["f:bin/tool"]),
                ],
                &[],
            )],
            &["bin/tool: a.example/app installs a file, a.example/lib installs a file"],
            vec![],
        ),
        case(
            "two-that-are-coming-have-one-directory",
            vec![clashes(
                &[
                    manifest("app@1.0.0", &["d:bin", "f:bin/a"]),
                    manifest("lib@1.0.0", &["d:bin", "f:bin/b"]),
                    // and one that has it only because it has something in it
                    manifest("tool@1.0.0", &["f:bin/c"]),
                ],
                &[],
            )],
            &["none"],
            vec![],
        ),
        case(
            "a-file-where-another-has-a-directory",
            vec![clashes(
                &[
                    manifest("app@1.0.0", &["f:share"]),
                    manifest("lib@1.0.0", &["d:share"]),
                ],
                &[],
            )],
            &["share: a.example/app installs a file, a.example/lib installs a dir"],
            vec![],
        ),
        case(
            "a-file-where-another-has-something-beneath",
            vec![clashes(
                &[
                    manifest("app@1.0.0", &["f:share"]),
                    manifest("lib@1.0.0", &["f:share/doc/a"]),
                ],
                &[],
            )],
            &["share: a.example/app installs a file, a.example/lib installs files inside it"],
            vec![],
        ),
        case(
            "a-symlink-where-another-has-a-directory",
            vec![clashes(
                &[
                    manifest("app@1.0.0", &["l:lib"]),
                    manifest("lib@1.0.0", &["d:lib"]),
                ],
                &[],
            )],
            &["lib: a.example/app installs a symlink, a.example/lib installs a dir"],
            vec![],
        ),
        case(
            "more-than-one-clash-in-order",
            vec![clashes(
                &[
                    manifest("zed@1.0.0", &["f:bin/a", "f:etc/z"]),
                    manifest("app@1.0.0", &["f:bin/a", "l:etc/z"]),
                    manifest("b.example/app@1.0.0", &["f:bin/a"]),
                ],
                &[],
            )],
            &[
                "bin/a: a.example/app installs a file, a.example/zed installs a file | \
               bin/a: a.example/app installs a file, b.example/app installs a file | \
               bin/a: a.example/zed installs a file, b.example/app installs a file | \
               etc/z: a.example/app installs a symlink, a.example/zed installs a file",
            ],
            vec![],
        ),
        case(
            "one-that-is-coming-and-one-that-is-installed",
            vec![
                record("app@1.0.0", &["d:bin", "f:bin/tool"]),
                clashes(&[manifest("lib@1.0.0", &["d:bin", "f:bin/tool"])], &[]),
                // the directory they both have is no clash
                clashes(&[manifest("lib@1.0.0", &["d:bin", "f:bin/other"])], &[]),
            ],
            &[
                "ok",
                "bin/tool: a.example/app installs a file, a.example/lib installs a file",
                "none",
            ],
            vec![held("app@1.0.0")],
        ),
        case(
            "what-is-leaving-is-not-in-the-way",
            vec![
                record("app@1.0.0", &["f:bin/tool"]),
                clashes(&[manifest("lib@1.0.0", &["f:bin/tool"])], &["app"]),
            ],
            &["ok", "none"],
            vec![held("app@1.0.0")],
        ),
        case(
            "a-package-takes-the-place-of-its-own-name",
            vec![
                record("app@1.0.0", &["f:bin/tool"]),
                clashes(&[manifest("app@2.0.0", &["f:bin/tool", "f:bin/more"])], &[]),
                // and not of another publisher's of that name
                clashes(&[manifest("b.example/app@2.0.0", &["f:bin/tool"])], &[]),
            ],
            &[
                "ok",
                "none",
                "bin/tool: a.example/app installs a file, b.example/app installs a file",
            ],
            vec![held("app@1.0.0")],
        ),
        case(
            "what-stays-beneath-is-found-past-much-that-is-leaving",
            {
                // more files of a package that is leaving than are looked at
                // at once, and after them one of a package that stays
                let many: Vec<String> = (0..70).map(|n| format!("f:share/a{n:02}")).collect();
                let many: Vec<&str> = many.iter().map(String::as_str).collect();
                vec![
                    record("big@1.0.0", &many),
                    record("kept@1.0.0", &["f:share/z"]),
                    clashes(&[manifest("lib@1.0.0", &["f:share"])], &["big"]),
                ]
            },
            &[
                "ok",
                "ok",
                "share: a.example/kept installs files inside it, a.example/lib installs a file",
            ],
            vec![held("big@1.0.0"), held("kept@1.0.0")],
        ),
        case(
            "a-file-where-something-installed-is-beneath",
            vec![
                record("app@1.0.0", &["f:share/doc/a"]),
                clashes(&[manifest("lib@1.0.0", &["f:share"])], &[]),
                clashes(&[manifest("lib@1.0.0", &["l:share/doc"])], &[]),
                // a path that only starts the same way is another path
                clashes(&[manifest("lib@1.0.0", &["f:share/do", "f:shar"])], &[]),
            ],
            &[
                "ok",
                "share: a.example/app installs files inside it, a.example/lib installs a file",
                "share/doc: a.example/app installs files inside it, a.example/lib installs a symlink",
                "none",
            ],
            vec![held("app@1.0.0")],
        ),
        case(
            "something-beneath-a-file-that-is-installed",
            vec![
                record("app@1.0.0", &["f:share", "l:lib"]),
                clashes(&[manifest("lib@1.0.0", &["f:share/doc/a", "f:lib/x"])], &[]),
            ],
            &[
                "ok",
                "lib: a.example/app installs a symlink, a.example/lib installs files inside it | \
                 share: a.example/app installs a file, a.example/lib installs files inside it",
            ],
            vec![held("app@1.0.0")],
        ),
        case(
            "what-a-package-that-stays-needs",
            vec![
                record("app@1.0.0", &["d:bin", "f:bin/app", "f:share/doc/a"]),
                record("lib@1.0.0", &["d:bin", "f:bin/lib"]),
                needs("bin/app", &[]),
                needs("bin/app", &["app"]),
                // a directory, by what is listed and by what is beneath
                needs("bin", &["app"]),
                needs("bin", &["app", "lib"]),
                needs("share", &[]),
                needs("share", &["app"]),
                // a path that only starts the same way is another path
                needs("shar", &[]),
                needs("share/do", &[]),
                needs("lib", &[]),
            ],
            &[
                "ok", "ok", "yes", "no", "yes", "no", "yes", "no", "no", "no", "no",
            ],
            vec![held("app@1.0.0"), held("lib@1.0.0")],
        ),
        // --- transactions ---
        with(
            case(
                "a-transaction-installs",
                vec![
                    unfinished(),
                    begin(
                        TX,
                        &[install("app")],
                        &[
                            does("install", "lib@1.0.0"),
                            does("install", "app@1.0.0") + " asked",
                        ],
                    ),
                    unfinished(),
                    complete(TX, 0, Some(manifest("lib@1.0.0", &["f:lib/a"]))),
                    complete(TX, 1, Some(manifest("app@1.0.0", app))),
                    finish_step(TX),
                    unfinished(),
                    owners("lib/a"),
                ],
                &[
                    "none",
                    "ok",
                    TX,
                    "ok",
                    "ok",
                    "ok",
                    "none",
                    "a.example/lib file",
                ],
                vec![
                    Held {
                        requested: true,
                        ..held("app@1.0.0")
                    },
                    held("lib@1.0.0"),
                ],
            ),
            vec![log(
                TX,
                "done",
                &[install("app")],
                &[
                    does("install", "lib@1.0.0") + " done",
                    does("install", "app@1.0.0") + " asked done",
                ],
            )],
        ),
        with(
            case(
                "operations-are-done-in-order",
                vec![
                    begin(
                        TX,
                        &[install("app")],
                        &[does("install", "lib@1.0.0"), does("install", "app@1.0.0")],
                    ),
                    // not the next one
                    complete(TX, 1, Some(manifest("app@1.0.0", app))),
                    // without its manifest, and with another's
                    complete(TX, 0, None),
                    complete(TX, 0, Some(manifest("lib@2.0.0", &[]))),
                    complete(TX, 0, Some(manifest("app@1.0.0", app))),
                    // not while one is not done
                    finish_step(TX),
                    complete(TX, 0, Some(manifest("lib@1.0.0", &[]))),
                    // done once
                    complete(TX, 0, Some(manifest("lib@1.0.0", &[]))),
                    complete(TX, 2, None),
                    complete(LATER, 0, None),
                ],
                &[
                    "ok",
                    "invalid-transaction",
                    "invalid-transaction",
                    "invalid-transaction",
                    "invalid-transaction",
                    "invalid-transaction",
                    "ok",
                    "invalid-transaction",
                    "invalid-transaction",
                    "no-such-transaction",
                ],
                vec![held("lib@1.0.0")],
            ),
            vec![log(
                TX,
                "open",
                &[install("app")],
                &[
                    does("install", "lib@1.0.0") + " done",
                    does("install", "app@1.0.0"),
                ],
            )],
        ),
        with(
            case(
                "nothing-else-changes-a-tree-while-one-is-open",
                vec![
                    record("app@1.0.0", app),
                    // what takes the place of an installed version says that
                    // it takes it out
                    begin(
                        TX,
                        &["upgrade".to_string()],
                        &[does("install", "app@2.0.0")],
                    ),
                    begin(
                        TX,
                        &["upgrade".to_string()],
                        &[does("install", "app@2.0.0"), does("remove", "app@1.0.0")],
                    ),
                    begin(LATER, &["upgrade".to_string()], &[]),
                    of("freeze", "app"),
                    of("ask", "app"),
                    close("abandon", TX),
                    // and once it is closed, they do
                    of("freeze", "app"),
                    begin(LATER, &["upgrade".to_string()], &[]),
                    close("finish", LATER),
                    // a closed one stays closed
                    close("abandon", TX),
                    close("finish", TX),
                    complete(TX, 0, Some(manifest("app@2.0.0", app))),
                    close("abandon", LAST),
                ],
                &[
                    "ok",
                    "invalid-transaction",
                    "ok",
                    "unfinished-transaction",
                    "unfinished-transaction",
                    "unfinished-transaction",
                    "ok",
                    "changed",
                    "ok",
                    "ok",
                    "invalid-transaction",
                    "invalid-transaction",
                    "invalid-transaction",
                    "no-such-transaction",
                ],
                vec![Held {
                    frozen: true,
                    ..held("app@1.0.0")
                }],
            ),
            vec![
                log(
                    TX,
                    "abandoned",
                    &["upgrade".to_string()],
                    &[does("install", "app@2.0.0"), does("remove", "app@1.0.0")],
                ),
                log(LATER, "done", &["upgrade".to_string()], &[]),
            ],
        ),
        with(
            case(
                "a-newer-version-in-place-of-an-older",
                vec![
                    asked(record("app@1.0.0", &["f:bin/app", "f:bin/old"])),
                    of("freeze", "app"),
                    of("thaw", "app"),
                    begin(
                        LATER,
                        &[format!("update {}", full("app"))],
                        &[
                            does("install", "app@2.0.0") + " asked",
                            does("remove", "app@1.0.0"),
                        ],
                    ),
                    complete(LATER, 0, Some(manifest("app@2.0.0", &["f:bin/app"]))),
                    // the older one is gone already, and the newer one stays
                    complete(LATER, 1, None),
                    close("finish", LATER),
                    owners("bin/old"),
                ],
                &["ok", "changed", "changed", "ok", "ok", "ok", "ok", "none"],
                vec![Held {
                    requested: true,
                    by: LATER.to_string(),
                    ..held("app@2.0.0")
                }],
            ),
            vec![log(
                LATER,
                "done",
                &[format!("update {}", full("app"))],
                &[
                    does("install", "app@2.0.0") + " asked done",
                    // what the removed one was
                    does("remove", "app@1.0.0") + " asked done",
                ],
            )],
        ),
        with(
            case(
                "what-is-removed-is-recorded-as-it-was",
                vec![
                    asked(record("app@1.0.0", app)),
                    record("lib@1.0.0", &[]),
                    of("freeze", "lib"),
                    begin(
                        LATER,
                        &[
                            format!("remove {}", full("app")),
                            format!("remove-with-dependents {}", full("lib")),
                        ],
                        &[does("remove", "app@1.0.0"), does("remove", "lib@1.0.0")],
                    ),
                    complete(LATER, 0, None),
                    complete(LATER, 1, None),
                    close("finish", LATER),
                    // one that reverses it, and puts back what was
                    reversing(
                        begin(
                            LAST,
                            &[install("app"), install("lib")],
                            &[does("install", "lib@1.0.0")],
                        ),
                        LATER,
                    ),
                    complete(LAST, 0, Some(manifest("lib@1.0.0", &[]))),
                    close("finish", LAST),
                ],
                &[
                    "ok", "ok", "changed", "ok", "ok", "ok", "ok", "ok", "ok", "ok",
                ],
                vec![Held {
                    by: LAST.to_string(),
                    ..held("lib@1.0.0")
                }],
            ),
            vec![
                log(
                    LATER,
                    "done",
                    &[
                        format!("remove {}", full("app")),
                        format!("remove-with-dependents {}", full("lib")),
                    ],
                    &[
                        does("remove", "app@1.0.0") + " asked done",
                        does("remove", "lib@1.0.0") + " frozen done",
                    ],
                ),
                Logged {
                    reverses: Some(LATER.to_string()),
                    ..log(
                        LAST,
                        "done",
                        &[install("app"), install("lib")],
                        &[does("install", "lib@1.0.0") + " done"],
                    )
                },
            ],
        ),
        with(
            case(
                "a-transaction-that-cannot-begin",
                vec![
                    record("app@1.0.0", app),
                    // removes what is not installed, in that version or at all
                    begin(TX, &[], &[does("remove", "app@2.0.0")]),
                    begin(TX, &[], &[does("remove", "lib@1.0.0")]),
                    // reverses one that is not there
                    reversing(begin(TX, &[], &[]), LATER),
                    unfinished(),
                    begin(TX, &[], &[]),
                    close("finish", TX),
                    // an id is used once
                    begin(TX, &[], &[]),
                ],
                &[
                    "ok",
                    "not-installed",
                    "not-installed",
                    "no-such-transaction",
                    "none",
                    "ok",
                    "ok",
                    "invalid-transaction",
                ],
                vec![held("app@1.0.0")],
            ),
            vec![log(TX, "done", &[], &[])],
        ),
    ]
}

fn trust_cases() -> Vec<Case> {
    let main = repo("https://host.example/repos/a.example/main", 10);
    let tools = Repo {
        shorthand: true,
        publish: Some("s3://bucket/a.example/tools".to_string()),
        channels: vec!["dev".to_string(), "stable".to_string()],
        prune: 3,
        disabled: true,
        fetch_credential: Some("reader".to_string()),
        publish_credential: Some("publisher".to_string()),
        ..repo("https://host.example/a.example/tools", 5)
    };
    let other = repo("file:///srv/b.example/main", 5);
    vec![
        listed(
            case(
                "the-trust-list-in-the-order-the-repositories-come",
                vec![
                    trust_list("add-repo", &main),
                    trust_list("add-repo", &tools),
                    trust_list("add-repo", &other),
                ],
                &["ok", "ok", "ok"],
                vec![],
            ),
            // a lower number first, and then by publisher and name
            vec![tools.clone(), other.clone(), main.clone()],
        ),
        listed(
            case(
                "a-repository-is-in-the-list-once",
                vec![
                    trust_list("add-repo", &main),
                    // somewhere else, and the same repository
                    trust_list("add-repo", &repo("file:///srv/a.example/main", 1)),
                    // another channel of it is a change to its entry
                    trust_list(
                        "update-repo",
                        &Repo {
                            channels: vec!["dev".to_string(), "stable".to_string()],
                            ..main.clone()
                        },
                    ),
                    trust_list("update-repo", &tools),
                    at("remove-repo", "a.example/tools"),
                    trust_list("add-repo", &other),
                    at("remove-repo", "b.example/main"),
                    at("remove-repo", "b.example/main"),
                ],
                &[
                    "ok",
                    "repository-exists",
                    "ok",
                    "no-such-repository",
                    "no-such-repository",
                    "ok",
                    "ok",
                    "no-such-repository",
                ],
                vec![],
            ),
            vec![Repo {
                channels: vec!["dev".to_string(), "stable".to_string()],
                ..main.clone()
            }],
        ),
        case(
            "an-entry-that-is-not-one",
            vec![
                trust_list(
                    "add-repo",
                    &Repo {
                        channels: vec![],
                        ..main.clone()
                    },
                ),
                trust_list(
                    "add-repo",
                    &Repo {
                        publish: Some("s3://bucket/a.example/other".to_string()),
                        ..main.clone()
                    },
                ),
                trust_list(
                    "add-repo",
                    &Repo {
                        publish: Some("s3://bucket/b.example/main".to_string()),
                        ..main.clone()
                    },
                ),
                trust_list(
                    "add-repo",
                    &Repo {
                        fetch_credential: Some(String::new()),
                        ..main.clone()
                    },
                ),
                trust_list(
                    "add-repo",
                    &Repo {
                        address: "ops://a.example/main".to_string(),
                        ..main.clone()
                    },
                ),
                trust_list(
                    "add-repo",
                    &Repo {
                        channels: vec!["Not One".to_string()],
                        ..main.clone()
                    },
                ),
            ],
            &[
                "invalid-channel",
                "invalid-repository",
                "invalid-repository",
                "invalid-repository",
                "invalid-repository",
                "invalid-channel",
            ],
            vec![],
        ),
        listed(
            case(
                "a-publishers-trust-snapshot",
                vec![
                    trust_list("add-repo", &main),
                    trust_list("add-repo", &tools),
                    at("trust", "a.example"),
                    set_trust(&snapshot("a.example", 0)),
                    at("trust", "a.example"),
                    at("trust", "b.example"),
                    // a later one takes its place
                    set_trust(&snapshot("a.example", 7)),
                    at("trust", "a.example"),
                    // it goes with the publisher's last repository
                    at("remove-repo", "a.example/main"),
                    at("trust", "a.example"),
                    at("remove-repo", "a.example/tools"),
                    at("trust", "a.example"),
                    trust_list("add-repo", &other),
                ],
                &[
                    "ok",
                    "ok",
                    "none",
                    "ok",
                    &snapshot("a.example", 0),
                    "none",
                    "ok",
                    &snapshot("a.example", 7),
                    "ok",
                    &snapshot("a.example", 7),
                    "ok",
                    "none",
                    "ok",
                ],
                vec![],
            ),
            vec![other.clone()],
        ),
        with(
            listed(
                case(
                    "the-trust-list-is-not-changed-while-a-transaction-is-open",
                    vec![
                        trust_list("add-repo", &main),
                        begin(TX, &[], &[]),
                        trust_list("add-repo", &other),
                        trust_list("update-repo", &main),
                        at("remove-repo", "a.example/main"),
                        // a snapshot is kept all the same: finishing needs one
                        set_trust(&snapshot("a.example", 0)),
                        close("abandon", TX),
                        trust_list("add-repo", &other),
                    ],
                    &[
                        "ok",
                        "ok",
                        "unfinished-transaction",
                        "unfinished-transaction",
                        "unfinished-transaction",
                        "ok",
                        "ok",
                        "ok",
                    ],
                    vec![],
                ),
                vec![other.clone(), main.clone()],
            ),
            vec![log(TX, "abandoned", &[], &[])],
        ),
    ]
}

fn finish_step(transaction: &str) -> Step {
    close("finish", transaction)
}

vector_tests!("testdata/vectors/state.json", Layout::Pretty);

#[test]
fn a_database_is_read_by_everybody_and_made_only_to_be_changed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let code = |result: orbital::Result<State>| match result {
        Ok(_) => "ok",
        Err(error) => pelz::Code::code(&error),
    };
    // one that is not there is not made to be read
    assert_eq!(code(State::open(&path, Access::ReadOnly)), "io");
    assert!(!path.exists());
    assert_eq!(code(State::open(&path, Access::Writable)), "ok");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o644);
    }
    // and nothing is beside it once it is closed
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    // what only reads does not change it
    let mut reader = State::open(&path, Access::ReadOnly).unwrap();
    let manifest = Manifest::from_json(manifest("app@1.0.0", &[]).as_bytes()).unwrap();
    let error = reader
        .record(&manifest, false, &TX.parse().unwrap())
        .unwrap_err();
    assert_eq!(pelz::Code::code(&error), "database");
    // a file that is not a tree's database is not taken for one
    std::fs::write(&path, "not a database, and long enough to be read as one").unwrap();
    assert_eq!(code(State::open(&path, Access::ReadOnly)), "invalid-tree");
    assert_eq!(code(State::open(&path, Access::Writable)), "invalid-tree");
}

/// A database of a version before has every table but those that were
/// added since: `config` in the second, those of a tree's intent in the
/// third, and what was written when it was configured in the fourth. It is
/// read as it is, and made this version when it is opened to be changed.
#[test]
fn a_database_of_the_version_before_is_read_and_then_upgraded() {
    use orbital::tree::{
        Access, IntentLayer, IntentRow, PROPERTIES, RecordedIntent, STATE_VERSION, Setting, State,
    };
    let dir = tempfile::tempdir().unwrap();
    let schema = |path: &std::path::Path| -> Vec<String> {
        let conn = rusqlite::Connection::open(path).unwrap();
        let mut read = conn
            .prepare("SELECT sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name")
            .unwrap();
        let rows = read.query_map([], |row| row.get::<_, String>(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    let version = |path: &std::path::Path| -> i64 {
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    };
    // one as it is made now
    let new = dir.path().join("new.db");
    drop(State::open(&new, Access::Writable).unwrap());
    assert_eq!(version(&new), STATE_VERSION);

    // and one as it was made before: without the table, and saying so
    let old = dir.path().join("old.db");
    drop(State::open(&old, Access::Writable).unwrap());
    {
        let conn = rusqlite::Connection::open(&old).unwrap();
        conn.execute_batch(
            "DROP TABLE config; DROP TABLE intent_layer_file; DROP TABLE intent; \
             DROP TABLE intent_layer; DROP TABLE rendered; PRAGMA user_version = 1;",
        )
        .unwrap();
    }
    // and one as it was made after that: with `config`, and no intent
    let second = dir.path().join("second.db");
    drop(State::open(&second, Access::Writable).unwrap());
    {
        let conn = rusqlite::Connection::open(&second).unwrap();
        conn.execute_batch(
            "INSERT INTO config VALUES ('properties', 'channel', 'String', 'beta'); \
             DROP TABLE intent_layer_file; DROP TABLE intent; DROP TABLE intent_layer; \
             DROP TABLE rendered; PRAGMA user_version = 2;",
        )
        .unwrap();
    }
    let reader = State::open(&second, Access::ReadOnly).unwrap();
    assert_eq!(reader.config(PROPERTIES).unwrap().len(), 1);
    assert_eq!(reader.intent().unwrap(), None);
    drop(reader);
    assert_eq!(version(&second), 2);
    let mut state = State::open(&second, Access::Writable).unwrap();
    assert_eq!(version(&second), STATE_VERSION);
    assert_eq!(schema(&second), schema(&new));
    // what it kept is kept, and it has no intent until it is given one
    assert_eq!(state.config(PROPERTIES).unwrap().len(), 1);
    assert_eq!(state.intent().unwrap(), None);
    let row = |kind: &str, name: &str, written: &str, value: &str| IntentRow {
        kind: kind.to_string(),
        name: name.to_string(),
        written: written.to_string(),
        value: value.to_string(),
    };
    let intent = RecordedIntent {
        // each kind in its order, and the kinds in the order of their names
        rows: vec![
            row("package", "a.example/zeta", "", "a.example/zeta"),
            row("package", "a.example/app", "", "a.example/app@1.0.0"),
            row("property", "channel", "String", "beta"),
            row("setting", "history", "", "7"),
        ],
        layers: vec![
            IntentLayer {
                mode: "exact".to_string(),
                origin: "Treefile".to_string(),
                applied: "2026-12-30T00:00:00Z".to_string(),
                source: "amends \"orbital:/treefile.pkl\"\n".to_string(),
                replayable: true,
                // the files it named, in the order of where they were
                files: vec![
                    ("a/x.otpl".to_string(), "one\n".to_string()),
                    ("b.otpl".to_string(), "<%= two %>".to_string()),
                ],
            },
            IntentLayer {
                mode: "layer".to_string(),
                origin: "More".to_string(),
                applied: "2026-12-30T00:00:01Z".to_string(),
                source: "import \"other.pkl\"\n".to_string(),
                replayable: false,
                files: Vec::new(),
            },
        ],
    };
    state.set_intent(Some(&intent)).unwrap();
    assert_eq!(state.intent().unwrap().as_ref(), Some(&intent));
    // one with no Treefile it is from is none
    let none = RecordedIntent {
        rows: intent.rows.clone(),
        layers: Vec::new(),
    };
    state.set_intent(Some(&none)).unwrap();
    assert_eq!(state.intent().unwrap(), None);
    state.set_intent(Some(&intent)).unwrap();
    state.set_intent(None).unwrap();
    assert_eq!(state.intent().unwrap(), None);
    drop(state);

    // and one as it was made after that: with an intent, and nothing of
    // what was written when it was configured
    let third = dir.path().join("third.db");
    let mut state = State::open(&third, Access::Writable).unwrap();
    state.set_intent(Some(&intent)).unwrap();
    drop(state);
    {
        let conn = rusqlite::Connection::open(&third).unwrap();
        conn.execute_batch(
            "DROP TABLE rendered; DROP TABLE intent_layer_file; PRAGMA user_version = 3;",
        )
        .unwrap();
    }
    // it has the intent, and none of the files its Treefiles named, which
    // that version did not keep
    let mut without = intent.clone();
    for layer in &mut without.layers {
        layer.files.clear();
    }
    let intent = without;
    let reader = State::open(&third, Access::ReadOnly).unwrap();
    assert_eq!(reader.intent().unwrap().as_ref(), Some(&intent));
    assert_eq!(reader.rendered().unwrap(), []);
    drop(reader);
    assert_eq!(version(&third), 3);
    let state = State::open(&third, Access::Writable).unwrap();
    assert_eq!(version(&third), STATE_VERSION);
    assert_eq!(schema(&third), schema(&new));
    assert_eq!(state.intent().unwrap().as_ref(), Some(&intent));
    assert_eq!(state.rendered().unwrap(), []);
    drop(state);
    // read as it is: it keeps nothing, and is not changed by being read
    let reader = State::open(&old, Access::ReadOnly).unwrap();
    assert_eq!(reader.config(PROPERTIES).unwrap(), []);
    assert_eq!(reader.installed().unwrap().len(), 0);
    drop(reader);
    assert_eq!(version(&old), 1);

    // opened to be changed, it is this version, with the same tables as
    // one that was made so
    let mut state = State::open(&old, Access::Writable).unwrap();
    assert_eq!(version(&old), STATE_VERSION);
    assert_eq!(schema(&old), schema(&new));
    let settings = [
        Setting {
            name: "channel".to_string(),
            kind: "String".to_string(),
            value: "beta".to_string(),
        },
        Setting {
            name: "history".to_string(),
            kind: "Int".to_string(),
            value: "9".to_string(),
        },
    ];
    state.set_config(PROPERTIES, &settings).unwrap();
    // each namespace is its own
    state.set_config("other", &settings[..1]).unwrap();
    assert_eq!(state.config(PROPERTIES).unwrap(), settings);
    // what a namespace is set to is all it has
    state.set_config(PROPERTIES, &settings[1..]).unwrap();
    assert_eq!(state.config(PROPERTIES).unwrap(), settings[1..]);
    assert_eq!(state.config("other").unwrap(), settings[..1]);
    assert_eq!(state.config("none").unwrap(), []);

    // one is set and unset alone, and the rest are as they were
    let channel = Setting {
        name: "channel".to_string(),
        kind: "String".to_string(),
        value: "dev".to_string(),
    };
    state.set(PROPERTIES, &channel).unwrap();
    state.set("other", &channel).unwrap();
    assert_eq!(
        state.config(PROPERTIES).unwrap(),
        [channel.clone(), settings[1].clone()]
    );
    assert_eq!(
        state.config("other").unwrap(),
        std::slice::from_ref(&channel)
    );
    assert!(state.unset(PROPERTIES, "history").unwrap());
    assert!(!state.unset(PROPERTIES, "history").unwrap());
    assert!(!state.unset("none", "channel").unwrap());
    // all of it, by namespace and then by name
    assert_eq!(
        state.settings().unwrap(),
        [
            ("other".to_string(), channel.clone()),
            (PROPERTIES.to_string(), channel.clone())
        ]
    );

    // a version that is neither is refused, to read and to change
    {
        let conn = rusqlite::Connection::open(&old).unwrap();
        conn.execute_batch("PRAGMA user_version = 5;").unwrap();
    }
    for access in [Access::ReadOnly, Access::Writable] {
        let error = State::open(&old, access).unwrap_err();
        assert_eq!(pelz::Code::code(&error), "unsupported-version");
    }
}
