//! The commands that are about a tree's packages.

use super::{carry_out, changing, parse, reading, show};
use crate::{
    Result,
    cli::{self, Cli, Command, Plan},
    out::{Out, bytes},
};
use orbital::{
    Action, Platform, Reference, Request,
    engine::{Dependents, InstallTarget, Orbital, Proposal, Treefile, foundation::on_behalf},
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

fn refreshed(out: &Out, orbital: &mut Orbital) -> Result<()> {
    let report = orbital.refresh()?;
    for (repository, error) in report.failures() {
        if !out.is_json() {
            eprintln!(
                "{} failed to refresh {repository}: {error}",
                out.note("warning:")
            );
        }
    }
    Ok(())
}

/// Register a tree that was just created, under the name that was given or
/// the first of `default`, `default-2`, … that is free, and make it current
/// where no tree is. Failing to is said, and stops nothing: the tree is there.
fn register(out: &Out, root: &std::path::Path, name: Option<&str>) -> Result<()> {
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
                if registry.current()?.is_none() {
                    registry.switch(&candidate)?;
                }
                super::trees::say_path(out);
                return Ok(());
            }
            Err(orbital::Error::TreeExists(_)) => continue,
            Err(error) => return Err(error.into()),
        }
    }
    if !out.is_json() {
        eprintln!(
            "{} the tree was created but not registered: register it with `ops tree add`",
            out.note("warning:")
        );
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
            let proposal = orbital.propose_update(&names(&update.packages)?)?;
            carry_out(cli, out, &mut orbital, &proposal)
        }
        Command::Apply { file, name } => {
            // from standard input, it is kept as a file for as long as it is read
            let kept;
            let file = match file.as_os_str() == "-" {
                true => {
                    let mut text = String::new();
                    std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)?;
                    kept = tempfile::tempdir()?;
                    let path = kept.path().join("Treefile");
                    std::fs::write(&path, text)?;
                    Treefile::load(&path)?
                }
                false => Treefile::load(file)?,
            };
            let open = super::tree(cli, out);
            let created = !open.ready();
            let mut orbital = open.writable().switch_user().with_treefile(&file)?;
            // A tree that was just created is registered, as `tree init` does.
            // The registry is the user's: what sudo runs registers nothing.
            if created && !on_behalf() {
                register(out, orbital.path(), name.as_deref())?;
            }
            // what the repositories have is fetched before anything is planned
            refreshed(out, &mut orbital)?;
            let proposal = orbital.propose_treefile(&file)?;
            carry_out(cli, out, &mut orbital, &proposal)
        }
        Command::Plan { change } => {
            let orbital = reading(cli, out)?;
            let proposal: Proposal = match change {
                Plan::Install(install) => orbital.propose_install(&targets(&install.packages)?)?,
                Plan::Remove(remove) => {
                    orbital.propose_remove(&names(&remove.packages)?, dependents(remove))?
                }
                Plan::Update(update) => orbital.propose_update(&names(&update.packages)?)?,
                Plan::Apply { file } => orbital.propose_treefile(&Treefile::load(file)?)?,
                Plan::Reverse { id } => orbital.propose_reversal(&parse(id)?)?,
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
            let rows: Vec<Value> = names
                .iter()
                .zip(&changed)
                .map(|(name, changed)| json!({"package": name.to_string(), "changed": changed}))
                .collect();
            out.say(json!({ did: rows }), |_| {
                names
                    .iter()
                    .zip(&changed)
                    .map(|(name, changed)| match changed {
                        true => format!("{name} is now {did}"),
                        false => format!("{name} is already {did}"),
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
                let rows = match builds {
                    true => every
                        .iter()
                        .map(|header| {
                            vec![
                                out.name(&name),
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
                                out.name(&name),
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
                out.table(&["package", version, "summary", "status"], rows)
            });
            Ok(())
        }
        Command::Info { package } => {
            let header = reading(cli, out)?.info(&parse(package)?)?;
            let requirements: Vec<String> = header
                .requirements
                .iter()
                .map(|requirement| {
                    let mut text =
                        format!("{} {}", requirement.method().as_str(), requirement.name());
                    if let Some(version) = requirement.version() {
                        text.push_str(&format!(" {} {version}", requirement.operator().as_str()));
                    }
                    text
                })
                .collect();
            out.say(
                json!({
                    "package": header.package_name().to_string(),
                    "version": header.version.to_string(),
                    "platform": header.platform().to_string(),
                    "summary": header.summary,
                    "description": header.description,
                    "license": header.license,
                    "requirements": requirements,
                }),
                |out| {
                    let mut lines = vec![
                        format!(
                            "{} {}",
                            out.name(&header.package_name().to_string()),
                            header.version
                        ),
                        format!("platform: {}", header.platform()),
                    ];
                    if !header.summary.is_empty() {
                        lines.push(header.summary.clone());
                    }
                    if let Some(license) = &header.license {
                        lines.push(format!("license: {license}"));
                    }
                    if !header.description.is_empty() {
                        lines.push(format!("\n{}", header.description));
                    }
                    if !requirements.is_empty() {
                        lines.push(format!("\nrequirements:\n  {}", requirements.join("\n  ")));
                    }
                    lines.join("\n")
                },
            );
            Ok(())
        }
        Command::Contents { package } => {
            let manifest = reading(cli, out)?.contents(&parse(package)?)?;
            let rows: Vec<(String, String)> = manifest
                .contents()
                .filter_map(|action| {
                    let kind = match action {
                        Action::Dir(_) => "dir",
                        Action::File(_) => "file",
                        Action::SymLink(_) => "symlink",
                        Action::Signature(_) => return None,
                    };
                    Some((kind.to_string(), action.path()?.to_string()))
                })
                .collect();
            out.say(
                json!({"package": manifest.id().to_string(), "contents": rows.iter().map(|(kind, path)| json!({"kind": kind, "path": path})).collect::<Vec<_>>()}),
                |out| {
                    rows.iter()
                        .map(|(kind, path)| format!("{} {path}", out.faint(&format!("{kind:<7}"))))
                        .collect::<Vec<_>>()
                        .join("\n")
                },
            );
            Ok(())
        }
        Command::Refresh => {
            let mut orbital = changing(cli, out)?;
            let report = orbital.refresh()?;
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
                    let mut lines: Vec<String> = failures
                        .iter()
                        .map(|(repository, error)| {
                            format!("{} failed to refresh {repository}: {error}", out.note("warning:"))
                        })
                        .collect();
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
            out.say(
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
