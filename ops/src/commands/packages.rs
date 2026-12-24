//! The commands that are about a tree's packages.

use super::{carry_out, changing, parse, reading, show};
use crate::{
    Result,
    cli::{self, Cli, Command, Plan},
    out::{Out, bytes},
};
use orbital::{
    Action, Platform, Reference, Request,
    engine::{Dependents, InstallTarget, Orbital, Proposal, Treefile},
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
        Command::Apply { file } => {
            let file = Treefile::load(file)?;
            let mut orbital = super::tree(cli, out)
                .writable()
                .switch_user()
                .with_treefile(&file)?;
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
        Command::Status { package } => {
            let orbital = reading(cli, out)?;
            // every version there is of the package, and which is installed
            let status = orbital.status(&parse(package)?)?;
            let held = status.installed.as_ref();
            let mut versions: Vec<&orbital::Header> = status.candidates.iter().collect();
            // what is installed is listed though no repository has it now
            if let Some(held) = held
                && !versions
                    .iter()
                    .any(|header| header.version == held.header().version)
            {
                versions.push(held.header());
            }
            versions.sort_by(|one, other| other.version.cmp(&one.version));
            let is_held = |header: &orbital::Header| {
                held.is_some_and(|held| held.header().version == header.version)
            };
            let frozen = held.is_some_and(|held| held.frozen);
            let value: Vec<Value> = versions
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
            out.say(
                json!({
                    "package": status.name.to_string(),
                    "installed": held.map(|held| held.header().version.to_string()),
                    "frozen": frozen,
                    "update": status.update.as_ref().map(|id| id.version().to_string()),
                    "versions": value,
                }),
                |out| {
                    let rows = versions
                        .iter()
                        .map(|header| {
                            vec![
                                out.name(&status.name.to_string()),
                                header.version.to_string(),
                                header.summary.clone(),
                                match (is_held(header), frozen) {
                                    (true, true) => out.note("frozen"),
                                    (true, false) => out.good("installed"),
                                    (false, _) => String::new(),
                                },
                            ]
                        })
                        .collect();
                    out.table(&["package", "version", "summary", "status"], rows)
                },
            );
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
