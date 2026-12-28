//! The commands that are about trees and the registry of them.

use super::{changing, parse, reading};
use crate::{
    Result,
    cli::{self, Cli, SecurityArg},
    out::Out,
    prompt::confirm,
};
use orbital::{
    Name, Platform,
    engine::{Orbital, foundation::on_behalf},
    tree::{CURRENT, Registry, Security, TreeConfig, tree_of, user_dir},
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
    if !on_path && !out.is_json() {
        eprintln!(
            "{} the current tree's bin directory is not on your PATH. Add this line to your shell profile:\n  export PATH=\"{}:$PATH\"",
            out.note("note:"),
            bin.display()
        );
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
            out.say(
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
            out.say(json!({"name": name.to_string()}), |out| {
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
            if !tree.path.join("bin").join(&program).is_file() && !out.is_json() {
                eprintln!(
                    "{} tree {} does not contain {program}, so `{program}` can no longer be run by name. Run it by its full path to switch to another tree, or install it in this tree",
                    out.note("warning:"),
                    tree.name,
                    program = program.to_string_lossy()
                );
            }
            say_path(out);
            out.say(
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
                out.say(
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
            out.say(
                json!({"name": registered.name.to_string(), "path": registered.path.display().to_string()}),
                |out| format!("Destroyed tree {}", out.name(registered.name.as_str())),
            );
            Ok(())
        }
        cli::Tree::Config { reversible } => {
            // here the switch is what the tree is to say, and not how this
            // run goes
            let security = &cli.security;
            let config = match (security, reversible) {
                (None, None) => *reading(cli, out)?.tree().config(),
                _ => {
                    let mut orbital = changing(cli, out)?;
                    let mut config = *orbital.tree().config();
                    if let Some(security) = security {
                        config.security = match security {
                            SecurityArg::Default => Security::Default,
                            SecurityArg::Offline => Security::Offline,
                        };
                    }
                    if let Some(reversible) = reversible {
                        config.reversible = *reversible;
                    }
                    orbital.set_config(&config)?;
                    config
                }
            };
            out.say(
                json!({"platform": config.platform.to_string(), "security": config.security.as_str(), "reversible": config.reversible}),
                |_| format!("platform: {}\nsecurity: {}\nreversible: {}", config.platform, config.security, config.reversible),
            );
            Ok(())
        }
    }
}
