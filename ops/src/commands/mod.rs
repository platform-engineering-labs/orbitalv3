//! What each command does.

mod archives;
#[cfg(feature = "bootstrap")]
mod bootstrap;
mod packages;
mod repos;
mod transactions;
mod trees;

use crate::{
    Result,
    cli::{Cli, Command},
    out::{Out, bytes},
    progress::Shown,
    prompt::{Ask, confirm},
};
use orbital::{
    engine::{Applied, Open, Orbital, Proposal},
    tree::{Change, Security},
};
use serde_json::{Value, json};

/// Do what was asked.
pub fn run(cli: &Cli, out: &Out) -> Result<()> {
    match &cli.command {
        Command::Version => {
            let version = env!("CARGO_PKG_VERSION");
            out.say(serde_json::json!({"version": version}), |_| {
                format!("ops {version}")
            });
            Ok(())
        }
        Command::Install(_)
        | Command::Remove(_)
        | Command::Update(_)
        | Command::Plan { .. }
        | Command::Apply { .. }
        | Command::Fetch(_)
        | Command::Freeze(_)
        | Command::Thaw(_)
        | Command::List
        | Command::Status { .. }
        | Command::Info { .. }
        | Command::Contents { .. }
        | Command::Refresh
        | Command::Cache { .. } => packages::run(cli, out),
        Command::Tree { command } => trees::run(cli, out, command),
        Command::Transaction { command } => transactions::run(cli, out, command),
        Command::Repo { .. }
        | Command::Publish(_)
        | Command::Yank { .. }
        | Command::Channel { .. } => repos::run(cli, out),
        Command::Opkg { command } => archives::opkg(cli, out, command),
        Command::Keypair { command } => archives::keypair(cli, out, command),
        #[cfg(feature = "bootstrap")]
        Command::Bootstrap { command } => bootstrap::run(cli, out, command),
    }
}

/// How the tree that was asked for is opened: the one `--tree` says, or the
/// current one.
fn tree(cli: &Cli, out: &Out) -> Open {
    // the tree that is named, or the one ops is in, or for an ops in no tree
    // the current one
    let open = match &cli.tree {
        Some(path) => Orbital::at(path),
        None => Orbital::for_program(),
    };
    // where ops runs again under sudo it is told the tree, unless the tree
    // was named to the command, which is passed as it was
    let open = match cli.tree_was_said {
        true => open,
        false => open.name_tree_with(|root| vec!["--tree".into(), root.into()]),
    };
    let open = match (cli.security, &cli.command) {
        // for `tree config` it is what the tree is to say
        (
            _,
            Command::Tree {
                command: crate::cli::Tree::Config { .. },
            },
        )
        | (None, _) => open,
        (Some(crate::cli::SecurityArg::Offline), _) => open.security(Security::Offline),
        (Some(crate::cli::SecurityArg::Default), _) => open.security(Security::Default),
    };
    let open = open.chooser(Ask {
        interactive: out.is_interactive(),
    });
    match out.is_json() {
        true => open,
        false => open.progress(Shown::new(out.is_interactive())),
    }
}

/// The tree, to read.
fn reading(cli: &Cli, out: &Out) -> Result<Orbital> {
    Ok(loosened(tree(cli, out).open()?))
}

/// Say so where this run checks publishers' keys less than the tree asks.
fn loosened(orbital: Orbital) -> Orbital {
    let tree = orbital.tree();
    if tree.security() == Security::Offline && tree.config().security == Security::Default {
        log::warn!(
            "--security offline: using the publisher keys stored in the tree, without checking \
             for expired or withdrawn keys"
        );
    }
    orbital
}

/// The tree, to change: as whoever it is changed by.
fn changing(cli: &Cli, out: &Out) -> Result<Orbital> {
    Ok(loosened(tree(cli, out).writable().switch_user().open()?))
}

/// A proposal, as a program reads it.
fn proposal_json(proposal: &Proposal) -> Value {
    json!({
        "operations": proposal.operations().iter().map(|operation| json!({
            "change": operation.change.as_str(),
            "package": operation.package.to_string(),
            "requested": operation.requested,
        })).collect::<Vec<_>>(),
        "fetch": proposal.fetch().iter().map(|fetch| json!({
            "package": fetch.id.to_string(),
            "size": fetch.size,
        })).collect::<Vec<_>>(),
        "marks": proposal.marks().iter().map(|mark| json!({
            "package": mark.name.to_string(),
            "requested": mark.requested,
        })).collect::<Vec<_>>(),
    })
}

/// A proposal, as a person reads it.
fn proposal_text(out: &Out, proposal: &Proposal) -> String {
    if proposal.is_noop() {
        return "Nothing to do".to_string();
    }
    let rows = proposal
        .operations()
        .iter()
        .map(|operation| {
            let change = match operation.change {
                Change::Install => out.good("install"),
                Change::Remove => out.bad("remove"),
            };
            let why = match (operation.change, operation.requested) {
                (Change::Install, true) => "requested",
                (Change::Install, false) => "dependency",
                (Change::Remove, _) => "",
            };
            vec![
                change,
                operation.package.name().to_string(),
                operation.package.version().to_string(),
                why.to_string(),
            ]
        })
        .collect();
    let mut text = out.table(&["", "package", "version", ""], rows);
    let size: u64 = proposal.fetch().iter().map(|fetch| fetch.size).sum();
    if !proposal.fetch().is_empty() {
        text.push_str(&format!(
            "\nArchives to fetch: {} ({})",
            proposal.fetch().len(),
            bytes(size)
        ));
    }
    for mark in proposal.marks() {
        let how = match mark.requested {
            true => "requested",
            false => "no longer requested",
        };
        text.push_str(&format!("\n{} will be marked as {how}", mark.name));
    }
    text.trim_start_matches('\n').to_string()
}

/// Show a proposal and say nothing is done: `plan`.
fn show(out: &Out, proposal: &Proposal) {
    out.say(proposal_json(proposal), |out| proposal_text(out, proposal));
}

/// Show a proposal, ask, and apply it.
fn carry_out(cli: &Cli, out: &Out, orbital: &mut Orbital, proposal: &Proposal) -> Result<()> {
    if proposal.is_noop() {
        // as a change that was applied is said, with nothing in it
        let mut value = proposal_json(proposal);
        value["transaction"] = Value::Null;
        value["marked"] = json!([]);
        out.say(value, |_| "Nothing to do".to_string());
        return Ok(());
    }
    if !out.is_json() {
        println!("{}", proposal_text(out, proposal));
    }
    confirm(out, cli.yes, "Proceed?")?;
    let applied = orbital.apply(proposal)?;
    done(out, proposal, &applied);
    Ok(())
}

/// Say what was applied.
fn done(out: &Out, proposal: &Proposal, applied: &Applied) {
    let mut value = proposal_json(proposal);
    value["transaction"] = match &applied.transaction {
        Some(id) => json!(id.to_string()),
        None => Value::Null,
    };
    value["marked"] = applied
        .marked
        .iter()
        .map(|mark| json!({"package": mark.name.to_string(), "requested": mark.requested}))
        .collect();
    out.say(value, |out| match &applied.transaction {
        Some(id) => format!("{} transaction {id}", out.good("Done:")),
        None => out.good("Done"),
    });
}

/// Parse what a command was given, or say what is wrong with it.
fn parse<T: std::str::FromStr<Err = orbital::Error>>(text: &str) -> Result<T> {
    Ok(text.parse::<T>()?)
}

/// A requirement as its three parts: what it is, the package, and the
/// version it asks for, if it asks for one.
fn requirement_parts(requirement: &orbital::Requirement) -> (String, String, String) {
    (
        requirement.method().as_str().to_string(),
        requirement.name().to_string(),
        match requirement.version() {
            Some(version) => format!("{} {version}", requirement.operator().as_str()),
            None => String::new(),
        },
    )
}

/// What a header says, for JSON: the same for a package of a tree and for
/// an archive.
fn header_json(header: &orbital::Header) -> Value {
    json!({
        "package": header.package_name().to_string(),
        "version": header.version.to_string(),
        "publisher": header.publisher.to_string(),
        "platform": header.platform().to_string(),
        "summary": header.summary,
        "description": header.description,
        "license": header.license,
        "originator": header.originator,
        "requirements": header.requirements.iter().map(|requirement| {
            let (method, package, version) = requirement_parts(requirement);
            [method, package, version].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
        }).collect::<Vec<_>>(),
        "metadata": header.metadata,
    })
}

/// What a header says, as tables: the package, with the rows of `more`
/// after its own; what it requires, if anything; and its metadata, if it
/// has any.
fn header_tables(out: &Out, header: &orbital::Header, more: Vec<(&str, String)>) -> String {
    // a description may be paragraphs, and long
    let line = |text: &str| out.cell(text, 72);
    let mut rows = vec![
        vec!["version".to_string(), header.version.to_string()],
        vec!["publisher".to_string(), header.publisher.to_string()],
        vec!["platform".to_string(), header.platform().to_string()],
    ];
    let mut row = |field: &str, value: &str| {
        if !value.is_empty() {
            rows.push(vec![field.to_string(), line(value)]);
        }
    };
    row("license", header.license.as_deref().unwrap_or_default());
    row(
        "originator",
        header.originator.as_deref().unwrap_or_default(),
    );
    row("summary", &header.summary);
    row("description", &header.description);
    for (field, value) in &more {
        row(field, value);
    }
    let name = header.package_name().to_string();
    let mut tables = vec![out.table(&["package", &name], rows)];
    let requirements: Vec<Vec<String>> = header
        .requirements
        .iter()
        .map(|requirement| {
            let (method, package, version) = requirement_parts(requirement);
            vec![method, package, version]
        })
        .collect();
    if !requirements.is_empty() {
        tables.push(out.table(&["requirement", "package", "version"], requirements));
    }
    let metadata: Vec<Vec<String>> = header
        .metadata
        .iter()
        .flat_map(|(namespace, values)| {
            values
                .iter()
                .map(move |(key, value)| vec![namespace.clone(), key.clone(), line(value)])
        })
        .collect();
    if !metadata.is_empty() {
        tables.push(out.table(&["metadata", "key", "value"], metadata));
    }
    out.stack(tables)
}

/// What a package has, for JSON: each directory, file and link, a file with
/// its size and a link with what it points to.
fn contents_json(manifest: &orbital::Manifest) -> Value {
    let contents: Vec<Value> = manifest
        .contents()
        .filter_map(|action| {
            let path = action.path()?.to_string();
            Some(match action {
                orbital::Action::Dir(_) => {
                    json!({"kind": "dir", "path": path, "size": null, "target": null})
                }
                orbital::Action::File(file) => {
                    json!({"kind": "file", "path": path, "size": file.size, "target": null})
                }
                orbital::Action::SymLink(link) => {
                    json!({"kind": "symlink", "path": path, "size": null, "target": link.target.to_string()})
                }
                orbital::Action::Signature(_) => return None,
            })
        })
        .collect();
    json!({"package": manifest.id().to_string(), "contents": contents})
}

/// What a package has, a line each: a file with its size, and a link with
/// what it points to.
fn contents_text(out: &Out, manifest: &orbital::Manifest) -> String {
    manifest
        .contents()
        .filter_map(|action| {
            let path = action.path()?;
            let kind = |kind: &str| out.faint(&format!("{kind:<7}"));
            Some(match action {
                orbital::Action::Dir(_) => format!("{} {path}", kind("dir")),
                orbital::Action::File(file) => {
                    format!("{} {path} {}", kind("file"), out.faint(&bytes(file.size)))
                }
                orbital::Action::SymLink(link) => {
                    format!("{} {path} -> {}", kind("symlink"), link.target)
                }
                orbital::Action::Signature(_) => return None,
            })
        })
        .collect::<Vec<_>>()
        .join("\n")
}
