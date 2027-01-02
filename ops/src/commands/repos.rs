//! The commands that are about repositories: a tree's trust list, what a
//! repository has, and changing one.

use super::{changing, parse, reading};
use crate::{
    Failure, Result,
    cli::{self, Cli, Command, OfRepository},
    out::Out,
    prompt::confirm,
};
use orbital::{
    Id, Platform,
    engine::{Orbital, TrustedRepository, View},
    repository::{Changed, Channel, GRACE, Named, RepositoryName, platforms},
    tree::TrustEntry,
};
use serde_json::{Value, json};
use std::time::SystemTime;

/// The repository that was named, or the tree's only one.
fn named(orbital: &Orbital, name: Option<&str>) -> Result<RepositoryName> {
    if let Some(name) = name {
        return parse(name);
    }
    let all = orbital.repositories()?;
    match all.as_slice() {
        [only] => Ok(only.repository()),
        [] => Err(Failure::Usage(
            "the tree has no repositories: add one with `ops repo add`".to_string(),
        )),
        _ => Err(Failure::Usage(
            "the tree has more than one repository: specify one as publisher/name".to_string(),
        )),
    }
}

/// A repository of the tree's, with what changes it done to the platforms
/// that were said.
fn handle<'a>(orbital: &'a Orbital, of: &OfRepository) -> Result<TrustedRepository<'a>> {
    let repository = orbital.repository(&named(orbital, of.repo.as_deref())?)?;
    match of.platform.is_empty() {
        true => Ok(repository),
        false => Ok(repository.on(&said(of)?)),
    }
}

fn said(of: &OfRepository) -> Result<Vec<Platform>> {
    of.platform.iter().map(|text| parse(text)).collect()
}

/// The platforms a command goes over: the ones that were said, or all.
fn each(of: &OfRepository) -> Result<Vec<Platform>> {
    match of.platform.is_empty() {
        true => Ok(platforms()),
        false => said(of),
    }
}

fn ids(ids: &[Id]) -> Vec<String> {
    ids.iter().map(ToString::to_string).collect()
}

/// Say what a change did, platform by platform.
fn changed(out: &Out, what: &str, changed: &[Changed]) {
    out.say(
        json!({ what: changed.iter().map(|one| json!({
            "platform": one.platform.to_string(),
            "changed": one.changed,
            "removed": ids(&one.removed),
        })).collect::<Vec<_>>() }),
        |_| {
            changed
                .iter()
                .map(|one| {
                    let mut line = match one.changed {
                        true => format!("{}: {what}", one.platform),
                        false => format!("{}: nothing to do", one.platform),
                    };
                    for id in &one.removed {
                        line.push_str(&format!("\n  removed {id}"));
                    }
                    line
                })
                .collect::<Vec<_>>()
                .join("\n")
        },
    );
}

pub fn run(cli: &Cli, out: &Out) -> Result<()> {
    match &cli.command {
        Command::Repo { command } => repo(cli, out, command),
        Command::Publish(publish) => {
            let orbital = reading(cli, out)?;
            let mut repository = orbital.repository(&named(&orbital, publish.repo.as_deref())?)?;
            if let Some(keep) = publish.keep {
                repository = repository.pruning(keep);
            }
            let channels: Vec<Channel> = publish
                .channel
                .iter()
                .map(|text| parse(text))
                .collect::<Result<_>>()?;
            let published = repository.publish(&publish.archives, &channels)?;
            out.say(
                json!({"published": published.iter().map(|one| json!({
                    "platform": one.platform.to_string(),
                    "added": ids(&one.added),
                    "had": ids(&one.had),
                    "removed": ids(&one.removed),
                })).collect::<Vec<_>>()}),
                |out| {
                    let mut lines = Vec::new();
                    for one in &published {
                        for id in &one.added {
                            lines.push(format!(
                                "{} {id} for {}",
                                out.good("Published"),
                                one.platform
                            ));
                        }
                        for id in &one.had {
                            lines.push(format!("{id} is already published for {}", one.platform));
                        }
                        for id in &one.removed {
                            lines.push(format!(
                                "{} {id} from {}",
                                out.note("Removed"),
                                one.platform
                            ));
                        }
                    }
                    lines.join("\n")
                },
            );
            Ok(())
        }
        Command::Yank { id, of } => {
            let id: Id = parse(id)?;
            let orbital = reading(cli, out)?;
            let repository = handle(&orbital, of)?;
            confirm(
                out,
                cli.yes,
                &format!(
                    "Yanking is permanent: {id} can never be published to {} again. Yank it?",
                    repository.name()
                ),
            )?;
            changed(out, "yanked", &repository.yank(&id)?);
            Ok(())
        }
        Command::Channel { command } => {
            let orbital = reading(cli, out)?;
            match command {
                cli::Channel::Add { id, channel, of } => {
                    let done =
                        handle(&orbital, of)?.add_to_channel(&parse(id)?, &parse(channel)?)?;
                    changed(out, "added", &done);
                }
                cli::Channel::Remove { id, channel, of } => {
                    let done =
                        handle(&orbital, of)?.remove_from_channel(&parse(id)?, &parse(channel)?)?;
                    changed(out, "removed", &done);
                }
            }
            Ok(())
        }
        _ => unreachable!("only the commands that are about repositories come here"),
    }
}

pub(super) fn entry_json(entry: &TrustEntry) -> Value {
    json!({
        "repository": entry.repository().to_string(),
        "address": entry.address.to_string(),
        "by_name": entry.shorthand,
        "publish": entry.publish.as_ref().map(ToString::to_string),
        "channels": entry.channels.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "priority": entry.priority,
        "keep": entry.prune,
        "enabled": entry.enabled,
    })
}

fn repo(cli: &Cli, out: &Out, command: &cli::Repo) -> Result<()> {
    match command {
        cli::Repo::Add {
            address,
            channel,
            publish,
            priority,
            keep,
        } => {
            let channels = channel
                .iter()
                .map(|text| parse(text))
                .collect::<Result<_>>()?;
            let named: Named = parse(address)?;
            let publish = publish.as_deref().map(parse).transpose()?;
            let mut orbital = changing(cli, out)?;
            let mut entry = match named {
                Named::Address(address) => TrustEntry::new(address, channels),
                // where it is now is looked up, and is only the last place
                // it was found: it is looked up again whenever it is used
                Named::Shorthand(name) => {
                    TrustEntry::named(orbital.resolve_repository(&name)?, channels)
                }
            };
            entry.publish = publish;
            entry.priority = *priority;
            entry.prune = *keep;
            orbital.add_repository(&entry)?;
            out.did(entry_json(&entry), |out| {
                let found = match entry.shorthand {
                    true => format!(", found at {}", entry.address),
                    false => String::new(),
                };
                format!(
                    "Added repository {}{found}. Run `ops refresh` to fetch its package metadata",
                    out.name(&entry.repository().to_string())
                )
            });
            Ok(())
        }
        cli::Repo::Remove { name } => {
            let name: RepositoryName = parse(name)?;
            let removed = changing(cli, out)?.remove_repository(&name)?;
            out.did(entry_json(&removed), |out| {
                format!("Removed repository {}", out.name(&name.to_string()))
            });
            Ok(())
        }
        cli::Repo::List => {
            let all = reading(cli, out)?.repositories()?;
            out.say(
                json!({"repositories": all.iter().map(entry_json).collect::<Vec<_>>()}),
                |out| {
                    let rows = all
                        .iter()
                        .map(|entry| {
                            vec![
                                out.name(&entry.repository().to_string()),
                                entry
                                    .channels
                                    .iter()
                                    .map(ToString::to_string)
                                    .collect::<Vec<_>>()
                                    .join(","),
                                entry.address.to_string(),
                                match entry.shorthand {
                                    true => "name".to_string(),
                                    false => "address".to_string(),
                                },
                                match entry.enabled {
                                    true => String::new(),
                                    false => out.note("disabled"),
                                },
                            ]
                        })
                        .collect();
                    match all.is_empty() {
                        true => "No repositories. Add one with `ops repo add`".to_string(),
                        false => {
                            out.table(&["repository", "channels", "address", "added by", ""], rows)
                        }
                    }
                },
            );
            Ok(())
        }
        cli::Repo::Contents { name, all } => {
            let orbital = reading(cli, out)?;
            let repository = orbital.repository(&named(&orbital, name.as_deref())?)?;
            let listed = repository.contents(match all {
                true => View::All,
                false => View::Subscribed,
            })?;
            out.say(
                json!({"packages": listed.iter().map(|one| json!({
                    "package": one.entry.id().to_string(),
                    "platform": one.platform.to_string(),
                    "channels": one.entry.channels.iter().map(ToString::to_string).collect::<Vec<_>>(),
                    "size": one.entry.size,
                })).collect::<Vec<_>>()}),
                |out| {
                    let rows = listed
                        .iter()
                        .map(|one| {
                            vec![
                                out.name(one.entry.header().name.as_str()),
                                one.entry.header().version.to_string(),
                                one.platform.to_string(),
                                one.entry
                                    .channels
                                    .iter()
                                    .map(ToString::to_string)
                                    .collect::<Vec<_>>()
                                    .join(","),
                            ]
                        })
                        .collect();
                    match listed.is_empty() {
                        true => "No packages found".to_string(),
                        false => out.table(&["package", "version", "platform", "channels"], rows),
                    }
                },
            );
            Ok(())
        }
        // by where it is to be: no tree is needed to make a repository
        cli::Repo::Init {
            name: Some(address),
            force,
        } if address.contains("://") => {
            let address: orbital::repository::Address = parse(address)?;
            let entry = TrustEntry::new(address, Default::default());
            let online = orbital::engine::Online::new()?;
            let operations = orbital::engine::Backends::operations(&online, &entry)?;
            let name = entry.repository().to_string();
            let emptied = init(
                cli,
                out,
                &name,
                *force,
                || operations.init(),
                || operations.reset(),
            )?;
            out.did(
                json!({"repository": name, "address": entry.address.to_string(), "emptied": emptied}),
                |out| {
                    format!(
                        "{} repository {} at {}",
                        if emptied { "Emptied" } else { "Created" },
                        out.name(&name),
                        entry.address
                    )
                },
            );
            Ok(())
        }
        cli::Repo::Init { name, force } => {
            let orbital = reading(cli, out)?;
            let name = named(&orbital, name.as_deref())?;
            let repository = orbital.repository(&name)?;
            // where it is published to, which is where it is made
            let entry = repository.entry();
            let address = entry.publish.as_ref().unwrap_or(&entry.address).to_string();
            let name = name.to_string();
            let emptied = init(
                cli,
                out,
                &name,
                *force,
                || repository.init(),
                || repository.reset(),
            )?;
            out.did(
                json!({"repository": name, "address": address, "emptied": emptied}),
                |out| {
                    format!(
                        "{} repository {}",
                        if emptied { "Emptied" } else { "Created" },
                        out.name(&name)
                    )
                },
            );
            Ok(())
        }
        cli::Repo::Clean { of, keep } => {
            let orbital = reading(cli, out)?;
            let mut repository = handle(&orbital, of)?;
            if let Some(keep) = keep {
                repository = repository.pruning(*keep);
            }
            let pruned = repository.prune()?;
            let before = SystemTime::now()
                .checked_sub(GRACE)
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let mut deleted = Vec::new();
            for platform in each(of)? {
                deleted.extend(repository.gc(platform, before)?);
            }
            let keys: Vec<String> = deleted.iter().map(ToString::to_string).collect();
            out.say(
                json!({
                    "removed": pruned.iter().filter(|one| !one.removed.is_empty()).map(|one| json!({
                        "platform": one.platform.to_string(),
                        "packages": ids(&one.removed),
                    })).collect::<Vec<_>>(),
                    "deleted": keys,
                }),
                |_| {
                    let mut lines = Vec::new();
                    for one in &pruned {
                        for id in &one.removed {
                            lines.push(format!("{}: removed {id}", one.platform));
                        }
                    }
                    for key in &keys {
                        lines.push(format!("deleted {key}"));
                    }
                    match lines.is_empty() {
                        true => "Nothing to clean".to_string(),
                        false => lines.join("\n"),
                    }
                },
            );
            Ok(())
        }
        cli::Repo::Repair(of) => {
            let orbital = reading(cli, out)?;
            changed(out, "repaired", &handle(&orbital, of)?.repair()?);
            Ok(())
        }
        cli::Repo::Verify(of) => {
            let orbital = reading(cli, out)?;
            let repository = handle(&orbital, of)?;
            let mut found = Vec::new();
            for platform in each(of)? {
                let check = repository.check(platform)?;
                if !check.unlisted.is_empty() || !check.missing.is_empty() {
                    found.push((platform, check));
                }
            }
            out.say(
                json!({"sound": found.is_empty(), "platforms": found.iter().map(|(platform, check)| json!({
                    "platform": platform.to_string(),
                    "unlisted": check.unlisted.iter().map(ToString::to_string).collect::<Vec<_>>(),
                    "missing": ids(&check.missing),
                })).collect::<Vec<_>>()}),
                |out| {
                    let mut lines = Vec::new();
                    for (platform, check) in &found {
                        for key in &check.unlisted {
                            lines.push(format!("{platform}: {} {key}", out.note("not in index:")));
                        }
                        for id in &check.missing {
                            lines.push(format!("{platform}: {} {id}", out.bad("missing archive:")));
                        }
                    }
                    match found.is_empty() {
                        true => out.good("The index matches the stored archives"),
                        false => {
                            lines.push(format!(
                                "{} the repository's index does not match its stored archives: run `ops repo repair` and `ops repo clean`",
                                out.bad("error:")
                            ));
                            lines.join("\n")
                        }
                    }
                },
            );
            // what was found is said once, as what the command found
            match found.is_empty() {
                true => Ok(()),
                false => Err(Failure::Found),
            }
        }
        cli::Repo::Set {
            name,
            channel,
            publish,
            no_publish,
            priority,
            keep,
            enable,
            disable,
        } => {
            let mut orbital = changing(cli, out)?;
            let name = named(&orbital, name.as_deref())?;
            let mut entry = orbital.repository(&name)?.entry().clone();
            if !channel.is_empty() {
                entry.channels = channel
                    .iter()
                    .map(|text| parse(text))
                    .collect::<Result<_>>()?;
            }
            if let Some(publish) = publish {
                entry.publish = Some(parse(publish)?);
            }
            if *no_publish {
                entry.publish = None;
            }
            if let Some(priority) = priority {
                entry.priority = *priority;
            }
            if let Some(keep) = keep {
                entry.prune = *keep;
            }
            if *enable {
                entry.enabled = true;
            }
            if *disable {
                entry.enabled = false;
            }
            orbital.update_repository(&entry)?;
            out.did(entry_json(&entry), |out| {
                format!(
                    "Updated repository {}",
                    out.name(&entry.repository().to_string())
                )
            });
            Ok(())
        }
    }
}

/// Make a repository, or with `force` empty the one that is there, after
/// asking. Says whether one was emptied. Nothing is deleted from a store that
/// is not a repository, forced or not.
fn init(
    cli: &Cli,
    out: &Out,
    name: &str,
    force: bool,
    make: impl FnOnce() -> orbital::Result<()>,
    empty: impl FnOnce() -> orbital::Result<()>,
) -> Result<bool> {
    match make() {
        Ok(()) => Ok(false),
        Err(orbital::Error::RepositoryExists(_)) if force => {
            confirm(
                out,
                cli.yes,
                &format!("Repository {name} already exists. Delete everything in it?"),
            )?;
            empty()?;
            Ok(true)
        }
        Err(error @ orbital::Error::RepositoryExists(_)) => Err(Failure::Hinted(
            error,
            "use `--force` to delete everything in it".to_string(),
        )),
        Err(other) => Err(other.into()),
    }
}
