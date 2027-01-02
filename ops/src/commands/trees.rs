//! The commands that are about trees and the registry of them.

use super::{changing, parse, reading};
use crate::{
    Result,
    cli::{self, Cli},
    out::Out,
    prompt::confirm,
};
use orbital::{
    Name, Platform,
    engine::{Applied, Online, Open, Orbital, Proposal, RepositoryRecords, foundation::on_behalf},
    repository::RepositoryName,
    tree::{
        CURRENT, DATA_DIR, Registry, Remote, Security, TreeConfig, TrustEntry, remove_files,
        repository_records, tree_of, user_dir,
    },
};
use serde_json::json;
use std::{
    collections::BTreeSet,
    ffi::OsString,
    path::{Path, PathBuf},
};

/// The user's registry. The first time it is asked for, it adopts the tree
/// ops is in, where it is in one: that tree is in it, as `default`, and is
/// the current tree.
pub(super) fn registry() -> Result<Registry> {
    let dir = user_dir()?;
    let made = Registry::open(&dir)?.is_none();
    let program = std::env::current_exe().ok();
    let registry = match made && program.as_deref().and_then(tree_of).is_some() {
        true => Registry::open_or_adopt(&dir, program.as_deref())?,
        false => Registry::open_or_create(&dir)?,
    };
    Ok(registry)
}

/// Where the current tree's programs are, for the user's `PATH`.
fn bin_of_current() -> Result<PathBuf> {
    Ok(user_dir()?.join(CURRENT).join("bin"))
}

/// Say the line to add to a `PATH` that the current tree's programs are not
/// on. It is said on standard error, and not to a program.
pub(super) fn say_path(out: &Out) {
    let Ok(bin) = bin_of_current() else { return };
    let on_path = std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir == bin));
    if !on_path {
        out.notice(&format!(
            "the current tree's bin directory is not on your PATH. Add this line to your shell profile:\n  export PATH=\"{}:$PATH\"",
            bin.display()
        ));
    }
}

/// Make a tree that was just registered the current one, where there is
/// none and the tree is for this machine, and say the line for the `PATH`.
/// A tree for another platform is never made current by being made or
/// registered: its programs, `ops` among them, are not ones this machine
/// runs, and the current tree is what is run by name. That is said, with
/// how it is made current on purpose. Gives whether the tree is the
/// current one.
pub(super) fn settle_current(
    out: &Out,
    registry: &mut Registry,
    name: &Name,
    platform: Platform,
) -> Result<bool> {
    let machine = Platform::current();
    let foreign = machine != Some(platform);
    if !foreign && registry.current()?.is_none() {
        registry.switch(name)?;
    }
    let current = registry.current()?.is_some_and(|tree| tree.name == *name);
    match foreign && !current {
        true => out.notice(&format!(
            "tree {name} is for {platform}, and this machine is {}, so it was not made the current tree. To make it the current tree anyway, run `ops tree switch {name}`",
            machine.map_or_else(|| "not a platform Orbital supports".to_string(), |machine| machine.to_string()),
        )),
        false => say_path(out),
    }
    Ok(current)
}

/// A number of things, with the word for them.
fn count(number: usize, word: &str) -> String {
    match number {
        1 => format!("1 {word}"),
        _ => format!("{number} {word}s"),
    }
}

/// A difference between a tree and its packages, as a program reads it.
fn issue_json(issue: &orbital::engine::Issue) -> serde_json::Value {
    json!({
        "package": issue.package.to_string(),
        "path": issue.path,
        "kind": issue.kind.map_or("dir", |kind| kind.as_str()),
        "fault": issue.fault.code(),
        "expected": issue.fault.expected(),
        "found": issue.fault.found(),
    })
}

/// Differences, as a person reads them: a table, by package and path.
fn issues_text<'a>(
    out: &Out,
    issues: impl Iterator<Item = (&'a orbital::engine::Issue, Option<&'a str>)>,
) -> String {
    let mut reasons = false;
    let rows: Vec<Vec<String>> = issues
        .map(|(issue, why)| {
            let mut row = vec![
                issue.package.to_string(),
                issue.path.clone(),
                issue.fault.to_string(),
            ];
            if let Some(why) = why {
                reasons = true;
                row.push(why.to_string());
            }
            row
        })
        .collect();
    match reasons {
        true => out.table(&["package", "path", "difference", "why"], rows),
        false => out.table(&["package", "path", "difference"], rows),
    }
}

/// DNS as a file says it, to `tree init` and `tree upgrade`, for the tests
/// of `ops`, which reach no network:
/// the record sets of a zone, as JSON, each a `name`, a `ttl` and its
/// `values`. A name the file does not have is absent. It is in a build
/// that is made to be tested and in no other: a release has none of it.
#[cfg(debug_assertions)]
mod standin {
    use orbital::opki::dns::{Lookup, TxtAnswer, TxtRrset};
    use std::{collections::BTreeMap, future::Future, pin::Pin};

    /// The variable that names the file.
    pub const VARIABLE: &str = "OPS_TEST_DNS";

    pub struct Zone(BTreeMap<String, TxtRrset>);

    impl Zone {
        pub fn read(file: &std::path::Path) -> crate::Result<Zone> {
            let sets: Vec<TxtRrset> = serde_json::from_slice(&std::fs::read(file)?)
                .map_err(|error| crate::Failure::Usage(format!("{VARIABLE}: {error}")))?;
            Ok(Zone(
                sets.into_iter()
                    .map(|set| (set.name.clone(), set))
                    .collect(),
            ))
        }
    }

    impl Lookup for Zone {
        fn txt<'a>(
            &'a self,
            name: &'a str,
        ) -> Pin<Box<dyn Future<Output = orbital::opki::Result<TxtAnswer>> + Send + 'a>> {
            Box::pin(async move {
                Ok(match self.0.get(name) {
                    Some(set) => TxtAnswer::Records {
                        values: set.values.clone(),
                        ttl: set.ttl,
                    },
                    None => TxtAnswer::Absent { ttl: 300 },
                })
            })
        }
    }
}

/// What reaches outside a tree that is made ready, or upgraded: DNS, and
/// a repository where its address says.
fn reach() -> Result<Box<dyn Remote>> {
    #[cfg(debug_assertions)]
    if let Some(file) = std::env::var_os(standin::VARIABLE) {
        let zone = standin::Zone::read(Path::new(&file))?;
        return Ok(Box::new(Online::with_lookup(zone)?));
    }
    Ok(Box::new(Online::new()?))
}

/// A tree that is opened, with DNS as a file says it where a test says one:
/// otherwise as it was, reaching outside as a tree does.
fn stood_in(open: Open) -> Open {
    #[cfg(debug_assertions)]
    if std::env::var_os(standin::VARIABLE).is_some()
        && let Ok(remote) = reach()
    {
        return open.remote(remote);
    }
    open
}

/// What a tree that was made ready was given: the default repository, as
/// the tree has it, and what installing `ops` in it did.
struct Given {
    entry: TrustEntry,
    proposal: Proposal,
    applied: Applied,
}

/// What a tree that is made ready is opened with: the default repository,
/// found by its short name now, before anything is made or destroyed to
/// make room, and what reaches it. With it are the records that were
/// looked up, which the tree is given so that it does not look them up
/// again.
fn with_default(cli: &Cli, out: &Out, open: Open) -> Result<(Open, RepositoryRecords)> {
    let name: RepositoryName = parse(cli::DEFAULT_REPOSITORY)?;
    let offline = matches!(cli.security, Some(cli::SecurityArg::Offline));
    if offline {
        return Err(orbital::Error::InvalidRequest(
            name.to_string(),
            "the default repository is found by looking up where it is, which is not done with the security `offline`",
        )
        .into());
    }
    let remote = reach()?;
    let found = repository_records(&*remote, &name.publisher)?;
    let address = orbital::repository::find(&name, &found)?;
    let entry = TrustEntry::named(address, [parse(cli::DEFAULT_CHANNEL)?].into());
    let open = open
        .remote(remote)
        .initial_repositories(vec![entry])
        .chooser(crate::prompt::Ask {
            interactive: out.is_interactive(),
        });
    let open = match cli.security {
        Some(cli::SecurityArg::Default) => open.security(Security::Default),
        _ => open,
    };
    let open = match out.is_json() {
        true => open,
        false => open.progress(crate::progress::Shown::new(out)),
    };
    Ok((open, RepositoryRecords::from([(name.publisher, found)])))
}

/// Make ready a tree that was just made with the default repository:
/// refresh it, and install `ops` in it, as `ops install` would, with
/// nothing asked. No intent is recorded: no Treefile is applied.
fn furnish(out: &Out, orbital: &mut Orbital) -> Result<Given> {
    let report = orbital.refresh()?;
    // a repository that cannot be read stops this, as it does not stop a
    // refresh: there is nothing else to install from
    if let Some((repository, error)) = report.failures().next() {
        return Err(crate::Failure::Met {
            code: pelz::Code::code(error),
            message: format!("failed to refresh {repository}: {error}"),
            hint: None,
        });
    }
    let proposal = orbital.propose_install(&[parse(cli::DEFAULT_PACKAGE)?])?;
    super::show_change(out, &proposal);
    let applied = orbital.apply(&proposal)?;
    let name: RepositoryName = parse(cli::DEFAULT_REPOSITORY)?;
    let entry = orbital
        .repositories()?
        .into_iter()
        .find(|entry| entry.repository() == name)
        .ok_or_else(|| orbital::Error::NoSuchRepository(name.to_string()))?;
    Ok(Given {
        entry,
        proposal,
        applied,
    })
}

/// The directories that making a tree at `path` would make: `path` and
/// those above it that are not there, the lowest first.
fn missing(path: &Path) -> Vec<PathBuf> {
    path.ancestors()
        .take_while(|at| !at.as_os_str().is_empty() && at.symlink_metadata().is_err())
        .map(Path::to_path_buf)
        .collect()
}

/// What is in a tree's directory beside the tree's own: `None` where it
/// cannot be read.
fn beside(root: &Path) -> Option<BTreeSet<OsString>> {
    let mut names = BTreeSet::new();
    for entry in std::fs::read_dir(root).ok()? {
        let name = entry.ok()?.file_name();
        if name != DATA_DIR {
            names.insert(name);
        }
    }
    Some(names)
}

/// Take away a tree that was just made and could not be made ready, and
/// nothing that was there before it: the files of what was installed, the
/// tree's own directory, whatever else has come to be in the tree's
/// directory since it was made, which `held` is what it had then, and the
/// directories that were made to put it in, `made`, where they are empty.
/// A directory that was there before stays, empty or not.
fn unmake(
    orbital: Orbital,
    held: Option<&BTreeSet<OsString>>,
    made: &[PathBuf],
) -> std::result::Result<(), orbital::Error> {
    let root = orbital.path().to_path_buf();
    {
        let state = orbital.tree().state()?;
        for package in state.installed()? {
            if let Some(record) = state.get(&package.header().package_name())? {
                remove_files(&root, &record.manifest, &mut |_| Ok(false))?;
            }
        }
    }
    let data = orbital.tree().data_dir();
    // the tree's lock is given up before what it is in is deleted
    drop(orbital);
    std::fs::remove_dir_all(&data)?;
    // what an operation that failed wrote is in no record
    if let Some(held) = held {
        for entry in std::fs::read_dir(&root)? {
            let entry = entry?;
            if held.contains(&entry.file_name()) {
                continue;
            }
            match entry.file_type()?.is_dir() {
                true => std::fs::remove_dir_all(entry.path())?,
                false => std::fs::remove_file(entry.path())?,
            }
        }
    }
    for dir in made {
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
    }
    Ok(())
}

/// What went wrong making a tree ready, with what `ops` says is to be
/// done about it: the tree can be made with nothing in it.
fn unmade(failure: crate::Failure, left: Option<&Path>) -> crate::Failure {
    use crate::Failure;
    let hint = match left {
        None => "no tree was created: run it again with `--empty` to create a tree with no repository and no package, which needs no network".to_string(),
        Some(root) => format!(
            "what was created could not all be removed: delete what is left at {}, or run it again with `--empty` to create a tree with no repository and no package",
            root.display()
        ),
    };
    match failure {
        Failure::Orbital(error) | Failure::Hinted(error, _) => Failure::Hinted(error, hint),
        Failure::Usage(why) | Failure::Advised(why, _) => Failure::Advised(why, hint),
        Failure::Met { code, message, .. } => Failure::Met {
            code,
            message,
            hint: Some(hint),
        },
        other => other,
    }
}

pub fn run(cli: &Cli, out: &Out, command: &cli::Tree) -> Result<()> {
    match command {
        cli::Tree::Init {
            name,
            path,
            empty,
            os,
            arch,
            force,
        } => {
            let name: Name = parse(name)?;
            let machine = Platform::current().ok_or_else(|| {
                orbital::Error::InvalidPlatform(
                    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
                    "this machine's platform is not supported: specify `--os` and `--arch`",
                )
            });
            let platform = match (os, arch) {
                (None, None) => machine?,
                (os, arch) => {
                    let (given_os, given_arch) = (
                        os.as_deref().map(parse).transpose()?,
                        arch.as_deref().map(parse).transpose()?,
                    );
                    match (given_os, given_arch) {
                        (Some(os), Some(arch)) => Platform::new(os, arch)?,
                        (os, arch) => {
                            let machine = machine?;
                            Platform::new(
                                os.unwrap_or(machine.os()),
                                arch.unwrap_or(machine.arch()),
                            )?
                        }
                    }
                }
            };
            let config = TreeConfig::new(platform)?;
            // a name that is taken by another tree is refused before anything
            // is created, not after
            if !on_behalf() {
                let registry = registry()?;
                if let Ok(taken) = registry.get(&name)
                    && registry.find(path)?.map(|found| found.name) != Some(taken.name)
                {
                    return Err(orbital::Error::TreeExists(format!(
                        "a tree named {name} is already registered: choose another name"
                    ))
                    .into());
                }
            }
            let mut open = Orbital::at(path).switch_user();
            // A tree that is made ready has the default repository, which
            // is found first: where it is not, nothing is made, and no tree
            // is destroyed to make room.
            let mut records = None;
            if !*empty {
                let (with, found) =
                    with_default(cli, out, open).map_err(|failure| unmade(failure, None))?;
                (open, records) = (with, Some(found));
            }
            if *force {
                // asked only where there is a tree to destroy
                if open.ready() {
                    confirm(
                        out,
                        cli.yes,
                        &format!("Destroy the existing tree at {} first?", path.display()),
                    )?;
                }
                open = open.force();
            }
            // what making the tree makes, for one that cannot be made ready
            let made = match empty {
                true => Vec::new(),
                false => missing(path),
            };
            let mut orbital = open.init(&config)?;
            let root = orbital.path().to_path_buf();
            let given = match records {
                None => {
                    drop(orbital);
                    None
                }
                // all of it, or no tree: one that cannot be made ready is
                // taken away, and the error is the one that was met
                Some(records) => {
                    let held = beside(&root);
                    orbital.tree().set_repository_records(records);
                    match furnish(out, &mut orbital) {
                        Ok(given) => Some(given),
                        Err(failure) => {
                            crate::progress::settle();
                            return Err(match unmake(orbital, held.as_ref(), &made) {
                                Ok(()) => unmade(failure, None),
                                Err(error) => {
                                    out.warning(&format!(
                                        "the tree at {} could not be removed: {error}",
                                        root.display()
                                    ));
                                    unmade(failure, Some(&root))
                                }
                            });
                        }
                    }
                }
            };
            // to a person, what installing did: a program has it with the rest
            if let (Some(given), false) = (&given, out.is_json()) {
                out.say(serde_json::Value::Null, |out| {
                    super::applied_text(out, &given.applied)
                });
            }
            // the registry is of who asked: what sudo runs for them makes the
            // tree, and registers nothing
            let mut current = false;
            if !on_behalf() {
                let mut registry = registry()?;
                // one that was there under the name, and was made over, is the same
                if registry.find(&root)?.is_none() {
                    registry.add(&name, &root)?;
                }
                current = settle_current(out, &mut registry, &name, platform)?;
            }
            // the same keys, whatever was made: one that was made empty has
            // no repository, and nothing was installed in it
            let mut value = json!({
                "name": name.to_string(),
                "path": root.display().to_string(),
                "platform": platform.to_string(),
                "current": current,
                "repository": null,
                "installed": null,
            });
            if let Some(given) = &given {
                value["repository"] = super::repos::entry_json(&given.entry);
                value["installed"] = super::applied_json(&given.proposal, &given.applied);
            }
            out.did(value, |out| {
                format!(
                    "Created tree {} at {} ({platform})",
                    out.name(name.as_str()),
                    root.display()
                )
            });
            Ok(())
        }
        cli::Tree::Add { name, path } => {
            let name: Name = parse(name)?;
            let mut registry = registry()?;
            registry.add(&name, path)?;
            // a tree that cannot be read to say what it is for is taken to
            // be for this machine, as it was
            let platform = Orbital::at(path)
                .open()
                .ok()
                .map(|orbital| orbital.tree().config().platform)
                .or_else(Platform::current);
            match platform {
                Some(platform) => {
                    settle_current(out, &mut registry, &name, platform)?;
                }
                None => {
                    if registry.current()?.is_none() {
                        registry.switch(&name)?;
                    }
                }
            }
            out.did(json!({"name": name.to_string()}), |out| {
                format!("Registered tree {}", out.name(name.as_str()))
            });
            Ok(())
        }
        cli::Tree::List => {
            let listed = registry()?.list()?;
            out.say(
                json!({"trees": listed.iter().map(|one| json!({
                    "name": one.tree.name.to_string(),
                    "path": one.tree.path.display().to_string(),
                    "current": one.current,
                    "missing": one.missing,
                })).collect::<Vec<_>>()}),
                |out| {
                    let rows = listed
                        .iter()
                        .map(|one| {
                            vec![
                                match one.current {
                                    true => out.good("*"),
                                    false => String::new(),
                                },
                                out.name(one.tree.name.as_str()),
                                one.tree.path.display().to_string(),
                                match one.missing {
                                    true => out.bad("missing"),
                                    false => String::new(),
                                },
                            ]
                        })
                        .collect();
                    match listed.is_empty() {
                        true => "No trees registered. Create one with `ops tree init`".to_string(),
                        false => out.table(&["", "name", "path", ""], rows),
                    }
                },
            );
            Ok(())
        }
        cli::Tree::Switch { name } => {
            // by its name, or by its path
            let mut registry = registry()?;
            let tree = registry.resolve(Some(name))?;
            registry.switch(&tree.name)?;
            // what is run by its name is then this tree's, and ops may not
            // be among it
            let program = std::env::current_exe()
                .ok()
                .and_then(|at| at.file_name().map(|name| name.to_os_string()))
                .unwrap_or_else(|| "ops".into());
            if !tree.path.join("bin").join(&program).is_file() {
                out.warning(&format!(
                    "tree {} does not contain {program}, so `{program}` can no longer be run by name. Run it by its full path to switch to another tree, or install it in this tree",
                    tree.name,
                    program = program.to_string_lossy()
                ));
            }
            say_path(out);
            out.did(
                json!({"current": tree.name.to_string(), "path": tree.path.display().to_string()}),
                |out| format!("Switched to tree {}", out.name(tree.name.as_str())),
            );
            Ok(())
        }
        cli::Tree::Forget { name } => {
            let name: Name = parse(name)?;
            let forgotten = registry()?.forget(&name)?;
            out.say(
                json!({"forgot": name.to_string(), "path": forgotten.path.display().to_string()}),
                |out| {
                    format!(
                        "Unregistered tree {}; nothing at {} was deleted",
                        out.name(name.as_str()),
                        forgotten.path.display()
                    )
                },
            );
            Ok(())
        }
        cli::Tree::Destroy { name, purge } => {
            // What sudo runs for somebody is told the tree, and asks no
            // registry which it is: the registry is of who asked.
            // So is a tree that was named by where it is.
            let what = match purge {
                true => "and delete everything in its directory",
                false => "(its installed packages and Orbital's own data)",
            };
            // A tree is said one way: by its name, or by where it is.
            if name.is_some() && cli.tree_was_said && !on_behalf() {
                return Err(crate::Failure::Usage(
                    "give the tree to destroy by name or with `--tree`, not both".to_string(),
                ));
            }
            // A name that is given is the tree, whatever `OPS_TREE` says:
            // what is in the environment does not take the place of what was
            // typed.
            if on_behalf() || (cli.tree.is_some() && name.is_none()) {
                let orbital = super::tree(cli, out).writable().switch_user().open()?;
                let path = orbital.path().to_path_buf();
                confirm(
                    out,
                    cli.yes,
                    &format!("Destroy the tree at {} {what}?", path.display()),
                )?;
                match purge {
                    true => orbital.purge()?,
                    false => orbital.destroy()?,
                }
                // no name: the registry was not asked which tree this is
                out.did(
                    json!({"name": null, "path": path.display().to_string()}),
                    |_| format!("Destroyed the tree at {}", path.display()),
                );
                return Ok(());
            }
            let registered = registry()?.resolve(name.as_deref())?;
            // opened first: where the tree is root's, ops runs again here,
            // and it is what runs again that asks
            let orbital = Orbital::at(&registered.path)
                .name_tree_with(|root| vec!["--tree".into(), root.into()])
                .writable()
                .switch_user()
                .open()?;
            confirm(
                out,
                cli.yes,
                &format!(
                    "Destroy tree {} at {} {what}?",
                    registered.name,
                    registered.path.display()
                ),
            )?;
            match purge {
                true => orbital.purge()?,
                false => orbital.destroy()?,
            }
            out.did(
                json!({"name": registered.name.to_string(), "path": registered.path.display().to_string()}),
                |out| format!("Destroyed tree {}", out.name(registered.name.as_str())),
            );
            Ok(())
        }
        cli::Tree::Upgrade { file, name } => upgrade(cli, out, file, name.as_deref()),
        cli::Tree::Verify { packages } => {
            let orbital = reading(cli, out)?;
            let names = packages
                .iter()
                .map(|text| parse(text))
                .collect::<Result<Vec<_>>>()?;
            let issues = orbital.verify(&names)?;
            out.say(
                json!({"sound": issues.is_empty(), "issues": issues.iter().map(issue_json).collect::<Vec<_>>()}),
                |out| match issues.is_empty() {
                    true => out.good("The tree matches its installed packages"),
                    false => format!(
                        "{}\n{} {} in the tree: run `ops tree repair`",
                        issues_text(out, issues.iter().map(|issue| (issue, None))),
                        out.bad("error:"),
                        count(issues.len(), "difference"),
                    ),
                },
            );
            // what was found is said once, as what the command found
            match issues.is_empty() {
                true => Ok(()),
                false => Err(crate::Failure::Found),
            }
        }
        cli::Tree::Repair { packages } => {
            let mut orbital = changing(cli, out)?;
            let names = packages
                .iter()
                .map(|text| parse(text))
                .collect::<Result<Vec<_>>>()?;
            let done = orbital.repair(&names)?;
            crate::progress::settle();
            out.did(
                json!({
                    "repaired": done.repaired.iter().map(issue_json).collect::<Vec<_>>(),
                    "unrepaired": done.unrepaired.iter().map(|left| {
                        let mut value = issue_json(&left.issue);
                        value["why"] = json!(left.why);
                        value
                    }).collect::<Vec<_>>(),
                }),
                |out| {
                    if done.repaired.is_empty() && done.unrepaired.is_empty() {
                        return "Nothing to repair: the tree matches its installed packages"
                            .to_string();
                    }
                    let mut lines = Vec::new();
                    if !done.repaired.is_empty() {
                        lines.push(issues_text(
                            out,
                            done.repaired.iter().map(|issue| (issue, None)),
                        ));
                        lines.push(format!(
                            "Repaired {}",
                            count(done.repaired.len(), "difference")
                        ));
                    }
                    if !done.unrepaired.is_empty() {
                        lines.push(issues_text(
                            out,
                            done.unrepaired
                                .iter()
                                .map(|left| (&left.issue, Some(left.why.as_str()))),
                        ));
                        lines.push(format!(
                            "{} {} could not be repaired",
                            out.bad("error:"),
                            count(done.unrepaired.len(), "difference"),
                        ));
                    }
                    lines.join("\n")
                },
            );
            match done.unrepaired.is_empty() {
                true => Ok(()),
                false => Err(crate::Failure::Found),
            }
        }
    }
}

/// Run `ops` again under `sudo`, in the place of this one, for a tree that
/// root owns: as a command that opens a tree to change it does, for one that
/// cannot be opened yet. What is returned is why that could not be done.
fn as_root(cli: &Cli, root: &std::path::Path) -> crate::Failure {
    use orbital::engine::foundation::{find_sudo, sudo_command};
    use std::os::unix::process::CommandExt;
    let Some(sudo) = find_sudo(None) else {
        return crate::Failure::Usage(format!(
            "{} is owned by root, and sudo was not found: run this as root",
            root.display()
        ));
    };
    let program = match std::env::current_exe().and_then(std::fs::canonicalize) {
        Ok(program) => program,
        Err(error) => return error.into(),
    };
    log::warn!(
        "{} is owned by root: root privileges are required to upgrade it, so sudo may ask for a password",
        root.display()
    );
    // what runs again is told the tree, unless it was named to this one
    let mut arguments: Vec<std::ffi::OsString> = match cli.tree_was_said {
        true => Vec::new(),
        false => vec!["--tree".into(), root.into()],
    };
    arguments.extend(std::env::args_os().skip(1));
    sudo_command(&sudo, &program, &arguments).exec().into()
}

/// Make a tree of the old orbital one of this orbital: see `v2::upgrade`.
fn upgrade(cli: &Cli, out: &Out, file: &std::path::Path, name: Option<&str>) -> Result<()> {
    use crate::v2::upgrade::{Found, KEPT, found, repositories_of, stage};
    use orbital::engine::InstallTarget;
    use std::os::unix::fs::MetadataExt;
    let usage = crate::Failure::Usage;

    let root = super::tree(cli, out).root()?;
    match found(&root) {
        Found::Old => {}
        Found::Current => {
            out.say(
                json!({"path": root.display().to_string(), "upgraded": false, "adopted": 0, "notes": [], "changes": [], "kept": null}),
                |_| format!("{} is already a current tree: nothing to upgrade", root.display()),
            );
            return Ok(());
        }
        Found::Neither => {
            return Err(usage(format!(
                "{} is not a tree made by Orbital 0.2",
                root.display()
            )));
        }
    }
    // As whoever the tree is changed by, before anything is read: what runs
    // again under sudo reads the Treefile itself. Root on a user's tree is
    // that user from here on, and a user on a tree that root owns, who
    // cannot write in it, runs this again as root.
    orbital::tree::become_owner(&root)?;
    if std::fs::metadata(&root)?.uid() == 0 && tempfile::tempfile_in(&root).is_err() {
        return Err(as_root(cli, &root));
    }

    // a tree of the old orbital kept no values: the Treefile is what it is
    // given now, and what it is given is kept by the tree it becomes
    super::packages::no_conflict(cli)?;
    let treefile_at = super::packages::treefile_path(file)?;
    // The Treefile is evaluated as one that is applied is. But it is not
    // recorded as the intent of the tree it becomes: the tree keeps every
    // package it had, which the Treefile need not list, and an intent of
    // the Treefile alone would have them removed the next time it is
    // applied. So the tree has no intent until a Treefile is applied to it.
    let asked = orbital::engine::Asked {
        files: vec![orbital::engine::TreefileAt {
            path: treefile_at.path().to_path_buf(),
            origin: match file.as_os_str() == "-" {
                true => "standard input".to_string(),
                false => file.display().to_string(),
            },
        }],
        layer: false,
        given: cli.properties.clone(),
        forget: false,
    };
    let now = time::OffsetDateTime::now_utc()
        .replace_nanosecond(0)
        .ok()
        .and_then(|now| {
            now.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_default();
    let outcome = orbital::engine::work_out(None, &[], &asked, &now)?;
    let treefile = outcome.intent.said.clone();
    treefile.validate()?;
    if treefile.repositories.is_empty() && treefile.named.is_empty() {
        return Err(usage(
            "the Treefile lists no repositories: the tree's packages are updated from them, so at least one is required".to_string(),
        ));
    }
    confirm(
        out,
        cli.yes,
        &format!(
            "Upgrade the tree at {} to the current format? Its repositories will be replaced by the Treefile's.",
            root.display()
        ),
    )?;

    // Where each repository that is given by its short name is, is looked
    // up before anything is staged, as it is for a tree that is made: one
    // that is not found stops the upgrade with the tree as it was.
    let online = reach()?;
    let security = match cli.security {
        Some(crate::cli::SecurityArg::Offline) => orbital::tree::Security::Offline,
        Some(crate::cli::SecurityArg::Default) => orbital::tree::Security::Default,
        None => treefile.security.unwrap_or_default(),
    };
    let (repositories, records) = repositories_of(&treefile, &*online, security)?;
    let mut staged = stage(&root, &repositories, |config| {
        config.security = treefile.security.unwrap_or(config.security);
        config.history = treefile.history.unwrap_or(config.history);
    })
    .map_err(usage)?;
    staged.records = records;
    let (adopted, notes) = (staged.packages, staged.notes.clone());
    for note in &notes {
        out.notice(note);
    }
    // what the update needs is had before the tree is changed, and what
    // fails here leaves it as it was
    let progress = |open: orbital::engine::Open| match out.is_json() {
        true => stood_in(open),
        false => stood_in(open).progress(crate::progress::Shown::new(out)),
    };
    if let Err(why) = staged.make_ready(progress, &*online) {
        staged.abandon().map_err(usage)?;
        return Err(usage(format!("{why}. The tree was not changed")));
    }
    staged.adopt().map_err(usage)?;

    // From here the tree is this orbital's, and is changed as any is: its
    // packages are updated, and what the Treefile lists and the tree does
    // not have is installed. Nothing is removed for not being listed.
    let mut orbital = progress(Orbital::at(&root).writable()).open()?;
    let mut changes = orbital.update(&[])?.changes();
    let installed: std::collections::BTreeSet<orbital::PackageName> = orbital
        .installed()?
        .iter()
        .map(|package| package.header().package_name())
        .collect();
    let missing: Vec<InstallTarget> = treefile
        .packages
        .iter()
        .filter(|request| {
            request
                .reference
                .package_name()
                .is_none_or(|name| !installed.contains(&name))
        })
        .map(|request| InstallTarget::Package(request.clone()))
        .collect();
    if !missing.is_empty() {
        changes.extend(orbital.install(&missing)?.changes());
    }
    let platform = orbital.tree().config().platform;
    drop(orbital);
    // the registry is of who asked: what sudo runs for them registers nothing
    if !on_behalf() {
        super::packages::register(out, &root, name, platform)?;
    }

    let kept = root.join(KEPT);
    out.say(
        json!({
            "path": root.display().to_string(),
            "upgraded": true,
            "adopted": adopted,
            "notes": notes,
            "changes": changes.iter().map(|change| json!({
                "package": change.name().to_string(),
                "from": change.from().map(ToString::to_string),
                "to": change.to().map(ToString::to_string),
            })).collect::<Vec<_>>(),
            "kept": kept.display().to_string(),
        }),
        |out| {
            let mut lines = vec![format!(
                "Upgraded the tree at {}: {adopted} packages kept",
                root.display()
            )];
            for change in &changes {
                lines.push(match (change.from(), change.to()) {
                    (Some(from), Some(to)) => {
                        format!("  {} {} {from} -> {to}", out.good("updated"), change.name())
                    }
                    (None, Some(to)) => {
                        format!("  {} {} {to}", out.good("installed"), change.name())
                    }
                    (Some(from), None) => {
                        format!("  {} {} {from}", out.bad("removed"), change.name())
                    }
                    (None, None) => String::new(),
                });
            }
            lines.push(format!(
                "The old Orbital's data is kept in {}: delete it once you are satisfied",
                kept.display()
            ));
            lines.join("\n")
        },
    );
    Ok(())
}
