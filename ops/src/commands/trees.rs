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
    engine::{Orbital, foundation::on_behalf},
    tree::{CURRENT, Registry, TreeConfig, tree_of, user_dir},
};
use serde_json::json;
use std::path::PathBuf;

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

pub fn run(cli: &Cli, out: &Out, command: &cli::Tree) -> Result<()> {
    match command {
        cli::Tree::Init {
            name,
            path,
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
            let orbital = open.init(&config)?;
            let root = orbital.path().to_path_buf();
            drop(orbital);
            // the registry is of who asked: what sudo runs for them makes the
            // tree, and registers nothing
            if !on_behalf() {
                let mut registry = registry()?;
                // one that was there under the name, and was made over, is the same
                if registry.find(&root)?.is_none() {
                    registry.add(&name, &root)?;
                }
                if registry.current()?.is_none() {
                    registry.switch(&name)?;
                }
                say_path(out);
            }
            out.did(
                json!({"name": name.to_string(), "path": root.display().to_string(), "platform": platform.to_string()}),
                |out| format!("Created tree {} at {} ({platform})",out.name(name.as_str()), root.display()),
            );
            Ok(())
        }
        cli::Tree::Add { name, path } => {
            let name: Name = parse(name)?;
            let mut registry = registry()?;
            registry.add(&name, path)?;
            if registry.current()?.is_none() {
                registry.switch(&name)?;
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
    let online = orbital::engine::Online::new()?;
    let security = match cli.security {
        Some(crate::cli::SecurityArg::Offline) => orbital::tree::Security::Offline,
        Some(crate::cli::SecurityArg::Default) => orbital::tree::Security::Default,
        None => treefile.security.unwrap_or_default(),
    };
    let (repositories, records) = repositories_of(&treefile, &online, security)?;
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
        true => open,
        false => open.progress(crate::progress::Shown::new(out)),
    };
    if let Err(why) = staged.make_ready(progress, &online) {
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
    drop(orbital);
    // the registry is of who asked: what sudo runs for them registers nothing
    if !on_behalf() {
        super::packages::register(out, &root, name)?;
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
