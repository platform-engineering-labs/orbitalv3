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
    engine::Orbital,
    tree::{Registry, Security, TreeConfig, user_dir},
};
use serde_json::json;

fn registry() -> Result<Registry> {
    Ok(Registry::open_or_create(&user_dir()?)?)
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
                    "there are no packages for this machine: say --os and --arch",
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
            let mut open = Orbital::at(path).switch_user();
            if *force {
                confirm(
                    out,
                    cli.yes,
                    &format!("The tree at {} is destroyed first.", path.display()),
                )?;
                open = open.force();
            }
            let orbital = open.init(&config)?;
            let root = orbital.path().to_path_buf();
            drop(orbital);
            let mut registry = registry()?;
            // one that was there under the name, and was made over, is the same
            if registry.find(&root)?.is_none() {
                registry.add(&name, &root)?;
            }
            if registry.current()?.is_none() {
                registry.switch(&name)?;
            }
            out.say(
                json!({"name": name.to_string(), "path": root.display().to_string(), "platform": platform.to_string()}),
                |out| format!("made the tree {} at {}, for {platform}", out.name(name.as_str()), root.display()),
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
                format!("registered {}", out.name(name.as_str()))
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
                        true => "no tree is registered: make one with tree init".to_string(),
                        false => out.table(&["", "name", "path", ""], rows),
                    }
                },
            );
            Ok(())
        }
        cli::Tree::Switch { name } => {
            let name: Name = parse(name)?;
            registry()?.switch(&name)?;
            out.say(json!({"current": name.to_string()}), |out| {
                format!("{} is the current tree", out.name(name.as_str()))
            });
            Ok(())
        }
        cli::Tree::Forget { name } => {
            let name: Name = parse(name)?;
            let forgotten = registry()?.forget(&name)?;
            out.say(
                json!({"forgot": name.to_string(), "path": forgotten.path.display().to_string()}),
                |out| {
                    format!(
                        "forgot {}: nothing at {} was deleted",
                        out.name(name.as_str()),
                        forgotten.path.display()
                    )
                },
            );
            Ok(())
        }
        cli::Tree::Destroy { name, nuke } => {
            let registered = registry()?.resolve(name.as_deref())?;
            let what = match nuke {
                true => "and everything in its directory is deleted",
                false => "is destroyed: what packages put in it, and what Orbital keeps of it",
            };
            confirm(
                out,
                cli.yes,
                &format!(
                    "The tree {} at {} {what}.",
                    registered.name,
                    registered.path.display()
                ),
            )?;
            let orbital = Orbital::at(&registered.path)
                .writable()
                .switch_user()
                .open()?;
            match nuke {
                true => orbital.nuke()?,
                false => orbital.destroy()?,
            }
            out.say(
                json!({"destroyed": registered.name.to_string(), "path": registered.path.display().to_string()}),
                |out| format!("destroyed {}", out.name(registered.name.as_str())),
            );
            Ok(())
        }
        cli::Tree::Config {
            security,
            reversible,
        } => {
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
