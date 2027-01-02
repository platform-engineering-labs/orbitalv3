//! The commands that are about a tree's packages.

use super::{
    carry_out, changing, contents_json, contents_text, header_json, header_tables, parse, reading,
    show,
};
use crate::{
    Result,
    cli::{self, Cli, Command, Plan},
    out::{Mark, Out, bytes},
};
use orbital::{
    Platform, Reference, Request,
    engine::{
        Dependents, InstallTarget, Orbital, PropertyKind, Proposal, Setting, foundation::on_behalf,
    },
};
use serde_json::{Value, json};

fn targets(texts: &[String]) -> Result<Vec<InstallTarget>> {
    texts.iter().map(|text| parse(text)).collect()
}

fn names(texts: &[String]) -> Result<Vec<Reference>> {
    texts.iter().map(|text| parse(text)).collect()
}

fn dependents(remove: &cli::Remove) -> Dependents {
    match remove.dependents {
        true => Dependents::Remove,
        false => Dependents::Keep,
    }
}

/// Warn of each repository that could not be refreshed, with what to do
/// about it as `ops` says it.
fn warn_of(out: &Out, report: &orbital::tree::RefreshReport) {
    for (repository, error) in report.failures() {
        // the hint is of the error, as a command that failed with it says
        let hint = crate::Failure::hint_of(error);
        out.warning_of(
            &format!("failed to refresh {repository}: {error}"),
            hint.as_deref(),
        );
    }
}

fn refreshed(out: &Out, orbital: &mut Orbital) -> Result<()> {
    let report = orbital.refresh()?;
    warn_of(out, &report);
    Ok(())
}

/// The Treefile at `file`, or the one on standard input for `-`.
pub(super) fn treefile_path(file: &std::path::Path) -> Result<crate::properties::Source> {
    Ok(crate::properties::path_of(file)?)
}

/// What is asked of the tree's intent by `files`, and what was read of them
/// from standard input, which is there for as long as it is kept.
fn asked_of(
    files: &[std::path::PathBuf],
    layer: bool,
    cli: &Cli,
    forget: bool,
) -> Result<(orbital::engine::Asked, Vec<crate::properties::Source>)> {
    let usage = |why: &str| crate::Failure::Usage(why.to_string());
    if files.is_empty() && layer {
        return Err(usage(
            "--layer needs a Treefile to lay over the tree's intent",
        ));
    }
    if files.len() > 1 && !layer {
        return Err(usage(
            "more than one Treefile was given: with --layer they are laid over the tree's intent in order, and without it one Treefile is the whole of it",
        ));
    }
    if files.iter().filter(|file| file.as_os_str() == "-").count() > 1 {
        return Err(usage("standard input can be given as a Treefile only once"));
    }
    let mut read = Vec::new();
    let mut sources = Vec::new();
    for file in files {
        let source = treefile_path(file)?;
        sources.push(orbital::engine::TreefileAt {
            path: source.path().to_path_buf(),
            origin: match file.as_os_str() == "-" {
                true => "standard input".to_string(),
                false => file.display().to_string(),
            },
        });
        read.push(source);
    }
    Ok((
        orbital::engine::Asked {
            files: sources,
            layer,
            given: cli.properties.clone(),
            forget,
        },
        read,
    ))
}

/// The namespace and the name of what is set, from `NAMESPACE.NAME`: the
/// namespace is what is before the first `.`.
fn key_of(key: &str) -> Result<(&str, &str)> {
    let plain = |text: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    match key.split_once('.') {
        Some((namespace, name)) if plain(namespace) && plain(name) => Ok((namespace, name)),
        _ => Err(crate::Failure::Usage(format!(
            "{key:?} is not NAMESPACE.NAME: letters, digits, `-` and `_`, with a `.` between the two, as in properties.channel"
        ))),
    }
}

/// Refuse a Treefile that has a property named as an option of ops is.
pub(super) fn no_conflict(cli: &Cli) -> Result<()> {
    match &cli.property_conflict {
        Some(conflict) => Err(crate::Failure::Usage(conflict.clone())),
        None => Ok(()),
    }
}

/// Register a tree that was just created, under the name that was given or
/// the first of `default`, `default-2`, … that is free, and make it current
/// where no tree is and it is for this machine, as `tree init` does: one
/// for another platform is registered and not made current, which is said.
/// Failing to is said, and stops nothing: the tree is there.
pub(super) fn register(
    out: &Out,
    root: &std::path::Path,
    name: Option<&str>,
    platform: Platform,
) -> Result<()> {
    let mut registry = super::trees::registry()?;
    if registry.find(root)?.is_some() {
        return Ok(());
    }
    let wanted = name.unwrap_or("default");
    let candidates = std::iter::once(wanted.to_string())
        .chain((2..=9).map(|n| format!("{wanted}-{n}")))
        // a name that was asked for is the only one tried
        .take(if name.is_some() { 1 } else { 9 });
    for candidate in candidates {
        let candidate: orbital::Name = parse(&candidate)?;
        match registry.add(&candidate, root) {
            Ok(()) => {
                super::trees::settle_current(out, &mut registry, &candidate, platform)?;
                return Ok(());
            }
            Err(orbital::Error::TreeExists(_)) => continue,
            Err(error) => return Err(error.into()),
        }
    }
    out.warning("the tree was created but not registered: register it with `ops tree add`");
    Ok(())
}

/// Say of each repository that what is planned gives by its short name
/// that it is, and where it is now: looked up, with nothing changed, or
/// why it could not be.
fn by_name(out: &Out, orbital: &Orbital, outcome: &orbital::engine::Outcome) -> Result<()> {
    let held = orbital.repositories()?;
    for named in &outcome.intent.said.named {
        let name = &named.name;
        let last = held
            .iter()
            .find(|entry| entry.shorthand && entry.repository() == *name);
        out.notice(&match (orbital.resolve_repository(name), last) {
            (Ok(address), _) => {
                format!("repository {name} is given by its short name: it is at {address}")
            }
            (Err(error), Some(entry)) => format!(
                "repository {name} is given by its short name: where it is now was not looked up ({error}). It was last found at {}",
                entry.address
            ),
            (Err(error), None) => format!(
                "repository {name} is given by its short name: where it is was not looked up ({error})"
            ),
        });
    }
    Ok(())
}

pub fn run(cli: &Cli, out: &Out) -> Result<()> {
    match &cli.command {
        Command::Install(install) => {
            let mut orbital = changing(cli, out)?;
            if install.refresh {
                refreshed(out, &mut orbital)?;
            }
            let proposal = orbital.propose_install(&targets(&install.packages)?)?;
            carry_out(cli, out, &mut orbital, &proposal)
        }
        Command::Remove(remove) => {
            let mut orbital = changing(cli, out)?;
            let proposal = orbital.propose_remove(&names(&remove.packages)?, dependents(remove))?;
            carry_out(cli, out, &mut orbital, &proposal)
        }
        Command::Update(update) => {
            let mut orbital = changing(cli, out)?;
            if update.refresh {
                refreshed(out, &mut orbital)?;
            }
            let proposal = orbital.propose_update(&names(&update.packages)?)?;
            carry_out(cli, out, &mut orbital, &proposal)
        }
        Command::Configure(given) => {
            let mut orbital = changing(cli, out)?;
            no_conflict(cli)?;
            let written = orbital.configure_given(&names(&given.packages)?, &cli.properties)?;
            out.say(
                json!({"configured": super::written_json(&written)}),
                |out| super::written_text(out, &written, false),
            );
            Ok(())
        }
        Command::Apply {
            files,
            layer,
            configure,
            name,
            reset_properties,
        } => {
            no_conflict(cli)?;
            if *configure {
                super::then_configure();
            }
            let (asked, _read) = asked_of(files, *layer, cli, *reset_properties)?;
            let open = super::tree(cli, out);
            let created = !open.ready();
            let (mut orbital, outcome) = open.writable().switch_user().with_intent(&asked)?;
            super::of_intent(&asked, &outcome);
            if asked.files.is_empty() {
                // said, so that nobody takes it for a Treefile they have
                // been editing
                out.notice(match outcome.as_recorded {
                    true => "no Treefile was given: applying the tree's recorded intent",
                    false => {
                        "no Treefile was given: the Treefiles the tree's intent is from were evaluated again"
                    }
                });
            }
            // A tree that was just created is registered, as `tree init` does.
            // The registry is the user's: what sudo runs registers nothing.
            if created && !on_behalf() {
                let platform = orbital.tree().config().platform;
                register(out, orbital.path(), name.as_deref(), platform)?;
            }
            // what the repositories have is fetched before anything is planned
            refreshed(out, &mut orbital)?;
            let proposal = orbital.propose_outcome(&outcome)?;
            carry_out(cli, out, &mut orbital, &proposal)
        }
        Command::Plan {
            change: Plan::Configure(given),
        } => {
            let orbital = reading(cli, out)?;
            no_conflict(cli)?;
            let written =
                orbital.plan_configure_given(&names(&given.packages)?, &cli.properties)?;
            out.say(
                json!({"configured": super::written_json(&written)}),
                |out| super::written_text(out, &written, true),
            );
            Ok(())
        }
        Command::Plan { change } => {
            let orbital = reading(cli, out)?;
            let proposal: Proposal = match change {
                Plan::Install(install) => orbital.propose_install(&targets(&install.packages)?)?,
                Plan::Remove(remove) => {
                    orbital.propose_remove(&names(&remove.packages)?, dependents(remove))?
                }
                Plan::Update(update) => orbital.propose_update(&names(&update.packages)?)?,
                Plan::Apply {
                    files,
                    layer,
                    reset_properties,
                } => {
                    no_conflict(cli)?;
                    let (asked, _read) = asked_of(files, *layer, cli, *reset_properties)?;
                    let outcome = orbital.plan_intent(&asked)?;
                    super::of_intent(&asked, &outcome);
                    by_name(out, &orbital, &outcome)?;
                    orbital.propose_outcome(&outcome)?
                }
                Plan::Reverse { id } => orbital.propose_reversal(&parse(id)?)?,
                // seen above: it is no change to what is installed
                Plan::Configure(_) => unreachable!("configuring is planned on its own"),
            };
            show(out, &proposal);
            Ok(())
        }
        Command::Fetch(fetch) => {
            let mut orbital = reading(cli, out)?;
            if fetch.refresh {
                orbital = changing(cli, out)?;
                refreshed(out, &mut orbital)?;
            }
            let requests: Vec<Request> = fetch
                .packages
                .iter()
                .map(|text| parse(text))
                .collect::<Result<_>>()?;
            let of = orbital.tree().config().platform;
            let platform = match (&fetch.os, &fetch.arch) {
                (None, None) => None,
                (os, arch) => Some(Platform::new(
                    os.as_deref().map(parse).transpose()?.unwrap_or(of.os()),
                    arch.as_deref().map(parse).transpose()?.unwrap_or(of.arch()),
                )?),
            };
            let fetched = orbital.fetch(&requests, platform, &fetch.output)?;
            let paths: Vec<String> = fetched
                .iter()
                .map(|path| path.display().to_string())
                .collect();
            out.say(json!({"fetched": paths}), |_| paths.join("\n"));
            Ok(())
        }
        Command::Freeze(given) | Command::Thaw(given) => {
            let freeze = matches!(cli.command, Command::Freeze(_));
            let mut orbital = changing(cli, out)?;
            let names = names(&given.packages)?;
            let changed = match freeze {
                true => orbital.freeze(&names)?,
                false => orbital.thaw(&names)?,
            };
            let did = match freeze {
                true => "frozen",
                false => "thawed",
            };
            // each by its whole name, as every other command says a package:
            // one that was named without its publisher is the installed one
            // of that name, where there is one such
            let installed = orbital.installed()?;
            let names: Vec<String> = names
                .iter()
                .map(|name| {
                    let mut of_name = installed
                        .iter()
                        .map(|package| package.header().package_name())
                        .filter(|package| match &name.publisher {
                            Some(publisher) => {
                                package.publisher == *publisher && package.name == name.name
                            }
                            None => package.name == name.name,
                        });
                    match (of_name.next(), of_name.next()) {
                        (Some(one), None) => one.to_string(),
                        _ => name.to_string(),
                    }
                })
                .collect();
            let rows: Vec<Value> = names
                .iter()
                .zip(&changed)
                .map(|(name, changed)| json!({"package": name, "changed": changed}))
                .collect();
            out.say(json!({ did: rows }), |out| {
                // each with the mark of what was done, where a person reads
                let done = match out.is_rich() {
                    true => format!("{} ", out.mark(Mark::Ok)),
                    false => String::new(),
                };
                names
                    .iter()
                    .zip(&changed)
                    .map(|(name, changed)| match changed {
                        true => format!("{done}{name} is now {did}"),
                        false => format!("{done}{name} is already {did}"),
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            Ok(())
        }
        Command::List => {
            let installed = reading(cli, out)?.installed()?;
            let value: Vec<Value> = installed
                .iter()
                .map(|package| {
                    json!({
                        "package": package.header().package_name().to_string(),
                        "version": package.header().version.to_string(),
                        "requested": package.requested,
                        "frozen": package.frozen,
                    })
                })
                .collect();
            out.say(json!({"installed": value}), |out| {
                if out.is_rich() && !installed.is_empty() {
                    let rows = installed
                        .iter()
                        .map(|package| {
                            let how = match (package.frozen, package.requested) {
                                (true, _) => out.note("frozen"),
                                (false, false) => out.faint("dependency"),
                                (false, true) => String::new(),
                            };
                            vec![
                                out.name(&package.header().package_name().to_string()),
                                out.version(&package.header().version),
                                out.faint(&out.built(&package.header().version)),
                                how,
                            ]
                        })
                        .collect();
                    let count = match installed.len() {
                        1 => "1 package".to_string(),
                        count => format!("{count} packages"),
                    };
                    return format!(
                        "{}\n\n  {}",
                        out.table(&["package", "version", "built", ""], rows),
                        out.faint(&count)
                    );
                }
                let rows = installed
                    .iter()
                    .map(|package| {
                        let mut how = Vec::new();
                        if !package.requested {
                            how.push("dependency");
                        }
                        if package.frozen {
                            how.push("frozen");
                        }
                        vec![
                            out.name(&package.header().package_name().to_string()),
                            package.header().version.to_string(),
                            how.join(", "),
                        ]
                    })
                    .collect();
                match installed.is_empty() {
                    true => "No packages installed".to_string(),
                    false => out.table(&["package", "version", ""], rows),
                }
            });
            Ok(())
        }
        Command::Status { package, builds } => {
            let orbital = reading(cli, out)?;
            // every release there is of the package, and which is installed
            let releases = orbital.releases(&parse(package)?)?;
            let held = releases.installed_build();
            let frozen = held.is_some_and(|held| held.frozen);
            let update = releases.update().map(|release| release.version().clone());
            let is_held = |header: &orbital::Header| {
                held.is_some_and(|held| held.header().version == header.version)
            };
            let listed: Vec<Value> = releases
                .iter()
                .map(|release| {
                    json!({
                        "version": release.version().to_string(),
                        "preferred": release.preferred().id().map(|id| id.to_string()).ok(),
                        "summary": release.preferred().summary,
                        "standing": release.standing().map(|standing| standing.as_str()),
                        "builds": release
                            .builds()
                            .iter()
                            .map(|build| build.version.to_string())
                            .collect::<Vec<_>>(),
                    })
                })
                .collect();
            let mut value = json!({
                "package": releases.name().to_string(),
                "installed": held.map(|held| held.header().version.to_string()),
                "frozen": frozen,
                "update": releases.update_build().map(|id| id.version().to_string()),
                "releases": listed,
            });
            // every build, the newest first, as the releases have them
            let every: Vec<&orbital::Header> = releases
                .iter()
                .flat_map(|release| release.builds())
                .collect();
            // only where every build was asked for, and null otherwise
            value["versions"] = Value::Null;
            if *builds {
                value["versions"] = every
                    .iter()
                    .map(|header| {
                        json!({
                            "version": header.version.to_string(),
                            "summary": header.summary,
                            "installed": is_held(header),
                            "frozen": is_held(header) && frozen,
                        })
                    })
                    .collect();
            }
            out.say(value, |out| {
                let name = releases.name().to_string();
                if out.is_rich() {
                    // the package and what it is, once, and its releases
                    // under it: the installed one marked, older ones faint
                    let summary = releases
                        .iter()
                        .next()
                        .map(|release| release.preferred().summary.clone())
                        .unwrap_or_default();
                    let mut lines = vec![out.name(&name)];
                    if !summary.is_empty() {
                        lines.push(out.faint(&summary));
                    }
                    lines.push(String::new());
                    let said =
                        |version: String, built: String, here: bool, state: String, old: bool| {
                            let mark = out.mark(if here { Mark::Here } else { Mark::Other });
                            match old {
                                true => vec![
                                    out.faint(&format!(
                                        "{} {version}",
                                        if out.has_unicode() { "○" } else { "o" }
                                    )),
                                    out.faint(&built),
                                    state,
                                ],
                                false => vec![
                                    format!(
                                        "{mark} {}",
                                        if here { out.name(&version) } else { version }
                                    ),
                                    out.faint(&built),
                                    state,
                                ],
                            }
                        };
                    let rows: Vec<Vec<String>> = match builds {
                        true => every
                            .iter()
                            .map(|header| {
                                let here = is_held(header);
                                let state = match (here, frozen) {
                                    (true, true) => out.note("frozen"),
                                    (true, false) => out.good("installed"),
                                    (false, _) => String::new(),
                                };
                                let old =
                                    held.is_some_and(|held| header.version < held.header().version);
                                said(
                                    header.version.to_string(),
                                    out.built(&header.version),
                                    here,
                                    state,
                                    old,
                                )
                            })
                            .collect(),
                        false => releases
                            .iter()
                            .map(|release| {
                                let here = release.is_installed();
                                let mut state = Vec::new();
                                match (here, frozen) {
                                    (true, true) => state.push(out.note("frozen")),
                                    (true, false) => state.push(out.good("installed")),
                                    (false, _) => {}
                                }
                                if update.as_ref() == Some(release.version()) {
                                    state.push(out.note(match here {
                                        true => "another build available",
                                        false => "update available",
                                    }));
                                }
                                let old =
                                    release.standing() == Some(orbital::engine::Standing::Older);
                                said(
                                    release.version().to_string(),
                                    out.built(&release.preferred().version),
                                    here,
                                    state.join(", "),
                                    old,
                                )
                            })
                            .collect(),
                    };
                    lines.push(out.table(&["", "", ""], rows));
                    if let Some(update) = &update
                        && !frozen
                    {
                        lines.push(String::new());
                        lines.push(format!(
                            "  {} ops update {} {}",
                            out.faint("Run"),
                            releases.name().name.as_str(),
                            out.faint(&format!("to move to {update}"))
                        ));
                    }
                    return lines.join("\n");
                }
                let rows = match builds {
                    true => every
                        .iter()
                        .map(|header| {
                            vec![
                                header.version.to_string(),
                                header.summary.clone(),
                                match (is_held(header), frozen) {
                                    (true, true) => out.note("frozen"),
                                    (true, false) => out.good("installed"),
                                    (false, _) => String::new(),
                                },
                            ]
                        })
                        .collect(),
                    false => releases
                        .iter()
                        .map(|release| {
                            let mut how = Vec::new();
                            match (release.is_installed(), frozen) {
                                (true, true) => how.push(out.note("frozen")),
                                (true, false) => how.push(out.good("installed")),
                                (false, _) => {}
                            }
                            if update.as_ref() == Some(release.version()) {
                                how.push(out.note(match release.is_installed() {
                                    true => "another build available",
                                    false => "update available",
                                }));
                            }
                            vec![
                                release.version().to_string(),
                                release.preferred().summary.clone(),
                                how.join(", "),
                            ]
                        })
                        .collect(),
                };
                let version = match builds {
                    true => "version",
                    false => "release",
                };
                // the package once, above what there is of it
                format!(
                    "{}\n{}",
                    out.name(&name),
                    out.table(&[version, "summary", "status"], rows)
                )
            });
            Ok(())
        }
        Command::Info { package } => {
            let header = reading(cli, out)?.info(&parse(package)?)?;
            out.say(header_json(&header), |out| {
                header_tables(out, &header, Vec::new())
            });
            Ok(())
        }
        Command::Contents { package } => {
            let manifest = reading(cli, out)?.contents(&parse(package)?)?;
            out.say(contents_json(&manifest), |out| {
                contents_text(out, &manifest)
            });
            Ok(())
        }
        Command::Intent {
            command: cli::Intent::Show { layers },
        } => {
            let Some(intent) = reading(cli, out)?.intent()? else {
                out.say(json!({"intent": null}), |_| {
                    "No intent is recorded: apply a Treefile with `ops apply FILE`".to_string()
                });
                return Ok(());
            };
            let treefile = intent.said.to_pkl(&intent.properties);
            out.say(
                json!({
                    "intent": intent.said.to_value(),
                    "properties": intent.properties.iter().map(|property| json!({
                        "name": property.name,
                        "type": property.kind,
                        "value": property.value,
                    })).collect::<Vec<_>>(),
                    "layers": intent.layers.iter().map(|layer| json!({
                        "mode": layer.mode,
                        "origin": layer.origin,
                        "applied": layer.applied,
                        "replayable": layer.replayable,
                    })).collect::<Vec<_>>(),
                    "treefile": treefile,
                }),
                |out| match layers {
                    false => treefile.trim_end().to_string(),
                    true => out.table(
                        &["#", "mode", "applied", "replayable", "treefile"],
                        intent
                            .layers
                            .iter()
                            .enumerate()
                            .map(|(index, layer)| {
                                vec![
                                    (index + 1).to_string(),
                                    layer.mode.clone(),
                                    layer.applied.clone(),
                                    match layer.replayable {
                                        true => "yes".to_string(),
                                        false => "no".to_string(),
                                    },
                                    layer.origin.clone(),
                                ]
                            })
                            .collect(),
                    ),
                },
            );
            Ok(())
        }
        Command::Intent {
            command: cli::Intent::Clear,
        } => {
            let mut orbital = changing(cli, out)?;
            let had = orbital.clear_intent()?;
            out.say(json!({"cleared": had}), |out| match had {
                true => out.good("Cleared the tree's intent"),
                false => "No intent is recorded: nothing to clear".to_string(),
            });
            Ok(())
        }
        Command::Cfg {
            command: cli::Cfg::Show { key },
        } => {
            // all of it, one namespace, or one value
            let wanted = match key.as_deref() {
                None => None,
                Some(key) if key.contains('.') => {
                    let (namespace, name) = key_of(key)?;
                    Some((namespace, Some(name)))
                }
                Some(namespace) => {
                    // held to what the namespace of a key is
                    key_of(&format!("{namespace}.x"))?;
                    Some((namespace, None))
                }
            };
            let settings: Vec<(String, Setting)> = reading(cli, out)?
                .settings()?
                .into_iter()
                .filter(|(namespace, setting)| match wanted {
                    None => true,
                    Some((of, name)) => {
                        namespace == of && name.is_none_or(|name| name == setting.name)
                    }
                })
                .collect();
            // one that was asked for by its name and is not there is said
            if let (Some((namespace, Some(name))), true) = (wanted, settings.is_empty()) {
                return Err(crate::Failure::Usage(format!(
                    "{namespace}.{name} is not set"
                )));
            }
            out.say(
                json!({"settings": settings.iter().map(|(namespace, setting)| json!({
                    "namespace": namespace,
                    "name": setting.name,
                    "type": setting.kind,
                    "value": setting.value,
                })).collect::<Vec<_>>()}),
                |out| match (settings.is_empty(), wanted) {
                    (true, _) => "Nothing is set".to_string(),
                    // one value, asked for by its name, is said alone
                    (false, Some((_, Some(_)))) => settings[0].1.value.clone(),
                    (false, _) => out.table(
                        &["name", "type", "value"],
                        settings
                            .iter()
                            .map(|(namespace, setting)| {
                                vec![
                                    format!("{namespace}.{}", setting.name),
                                    setting.kind.clone(),
                                    setting.value.clone(),
                                ]
                            })
                            .collect(),
                    ),
                },
            );
            Ok(())
        }
        Command::Cfg {
            command: cli::Cfg::Set { key, value, kind },
        } => {
            let (namespace, name) = key_of(key)?;
            let mut orbital = changing(cli, out)?;
            // What it is: as was said, or as it was set before, or as the
            // value looks.
            let before = orbital
                .settings()?
                .into_iter()
                .find(|(of, setting)| of == namespace && setting.name == name)
                .map(|(_, setting)| PropertyKind::of(&setting.kind));
            let said = kind.map(|kind| match kind {
                cli::ValueType::String => PropertyKind::String,
                cli::ValueType::Int => PropertyKind::Int,
                cli::ValueType::Float => PropertyKind::Float,
                cli::ValueType::Boolean => PropertyKind::Boolean,
            });
            let kind = said
                .or(before.filter(|kind| *kind != PropertyKind::Other))
                .filter(|kind| kind.fits(value) || said.is_some())
                .unwrap_or_else(|| PropertyKind::looks(value));
            if !kind.fits(value) {
                return Err(crate::Failure::Usage(format!(
                    "{value:?} is not {}",
                    match kind {
                        PropertyKind::Int => "an integer",
                        PropertyKind::Float => "a number",
                        _ => "true or false",
                    }
                )));
            }
            let setting = Setting {
                name: name.to_string(),
                kind: kind.as_str().to_string(),
                value: value.clone(),
            };
            orbital.set(namespace, &setting)?;
            out.did(
                json!({"namespace": namespace, "name": name, "type": setting.kind, "value": value}),
                |_| format!("Set {namespace}.{name} to {value}"),
            );
            Ok(())
        }
        Command::Cfg {
            command: cli::Cfg::Unset { key },
        } => {
            let (namespace, name) = key_of(key)?;
            let mut orbital = changing(cli, out)?;
            let removed = orbital.unset(namespace, name)?;
            out.did(
                json!({"namespace": namespace, "name": name, "removed": removed}),
                |_| match removed {
                    true => format!("Unset {namespace}.{name}"),
                    false => format!("{namespace}.{name} was not set"),
                },
            );
            Ok(())
        }
        Command::Refresh => {
            let mut orbital = changing(cli, out)?;
            let report = orbital.refresh()?;
            warn_of(out, &report);
            let failures: Vec<(String, String)> = report
                .failures()
                .map(|(repository, error)| (repository.to_string(), error.to_string()))
                .collect();
            out.say(
                json!({
                    "complete": report.is_complete(),
                    "repositories": report.repositories().iter().map(|one| one.repository.to_string()).collect::<Vec<_>>(),
                    "failures": failures.iter().map(|(repository, error)| json!({"repository": repository, "error": error})).collect::<Vec<_>>(),
                }),
                |out| {
                    // to a person each repository was said as it was
                    // refreshed, and one that could not be was warned of
                    if out.is_rich_err() {
                        return match failures.is_empty() {
                            true => String::new(),
                            false => format!(
                                "Refreshed {} of {} repositories",
                                report.repositories().len() - failures.len(),
                                report.repositories().len()
                            ),
                        };
                    }
                    let mut lines: Vec<String> = Vec::new();
                    lines.push(format!(
                        "Refreshed {} of {} repositories",
                        report.repositories().len() - failures.len(),
                        report.repositories().len()
                    ));
                    lines.join("\n")
                },
            );
            Ok(())
        }
        Command::Cache { command } => {
            let mut orbital = changing(cli, out)?;
            let cleaned = match command {
                cli::Cache::Clean => orbital.cache_clean()?,
                cli::Cache::Clear => orbital.cache_clear()?,
            };
            out.did(
                json!({"removed": cleaned.removed, "bytes": cleaned.bytes}),
                |_| {
                    format!(
                        "Deleted {} files ({})",
                        cleaned.removed.len(),
                        bytes(cleaned.bytes)
                    )
                },
            );
            Ok(())
        }
        _ => unreachable!("only the commands that are about packages come here"),
    }
}
