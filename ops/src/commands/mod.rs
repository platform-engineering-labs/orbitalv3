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
    out::{Mark, Out, bytes},
    progress::Shown,
    prompt::{Ask, confirm},
};
use orbital::{
    engine::{Applied, Open, Orbital, PackageChange, Proposal},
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
        | Command::Configure(_)
        | Command::Fetch(_)
        | Command::Freeze(_)
        | Command::Thaw(_)
        | Command::List
        | Command::Status { .. }
        | Command::Info { .. }
        | Command::Contents { .. }
        | Command::Refresh
        | Command::Cfg { .. }
        | Command::Intent { .. }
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
    let open = match cli.security {
        None => open,
        Some(crate::cli::SecurityArg::Offline) => open.security(Security::Offline),
        Some(crate::cli::SecurityArg::Default) => open.security(Security::Default),
    };
    let open = open.chooser(Ask {
        interactive: out.is_interactive(),
    });
    match out.is_json() {
        true => open,
        false => open.progress(Shown::new(out)),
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

thread_local! {
    /// Which Treefile a proposal is of, where it is of one: said with the
    /// proposal, and with what applying it did.
    static TREEFILE: std::cell::RefCell<Option<Value>> = const { std::cell::RefCell::new(None) };
    /// Whether the tree is configured after what is applied to it, and what
    /// configuring wrote, where it was: said with what applying did.
    static CONFIGURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static CONFIGURED: std::cell::RefCell<Option<Vec<orbital::engine::Written>>> = const { std::cell::RefCell::new(None) };
}

/// Have the tree configured after what is applied to it next.
fn then_configure() {
    CONFIGURE.with(|wanted| wanted.set(true));
}

/// Configure the tree, where that was asked for after what is applied.
fn configure_after(orbital: &mut Orbital) -> Result<()> {
    if CONFIGURE.with(std::cell::Cell::get) {
        let written = orbital.configure(&[])?;
        CONFIGURED.with(|kept| *kept.borrow_mut() = Some(written));
    }
    Ok(())
}

/// What configuring wrote, as a program reads it.
fn written_json(written: &[orbital::engine::Written]) -> Value {
    written
        .iter()
        .map(|one| {
            json!({
                "package": one.package.to_string(),
                "template": one.name,
                "path": one.path,
                "changed": one.changed,
            })
        })
        .collect()
}

/// What configuring wrote, as a person reads it: each file, and whether it
/// was written anew. `would` is for what was not written, and only seen.
fn written_text(out: &Out, written: &[orbital::engine::Written], would: bool) -> String {
    if written.is_empty() {
        return "Nothing to configure: no installed package has a template".to_string();
    }
    let rows = written
        .iter()
        .map(|one| {
            vec![
                match (one.changed, would) {
                    (true, true) => "write".to_string(),
                    (true, false) => out.good("wrote"),
                    (false, _) => "same".to_string(),
                },
                one.path.clone(),
                one.package.to_string(),
            ]
        })
        .collect();
    out.table(&["", "file", "package"], rows)
}

/// Say what was asked of the tree's intent, for what follows: the
/// Treefiles that were given, whether they were laid over the intent, and
/// whether the intent is the one the tree had, with nothing evaluated.
fn of_intent(asked: &orbital::engine::Asked, outcome: &orbital::engine::Outcome) {
    let said = json!({
        "files": asked.files.iter().map(|file| file.origin.clone()).collect::<Vec<_>>(),
        "layer": asked.layer,
        "recorded": outcome.as_recorded,
    });
    TREEFILE.with(|kept| *kept.borrow_mut() = Some(said));
}

/// A proposal, as a program reads it.
fn proposal_json(proposal: &Proposal) -> Value {
    let mut value = proposal_value(proposal);
    // only what applies a Treefile says one: its keys are its own
    if let Some(intent) = TREEFILE.with(|kept| kept.borrow().clone()) {
        value["intent"] = intent;
    }
    // and only what configured afterwards says what it wrote
    CONFIGURED.with(|kept| {
        if let Some(written) = kept.borrow().as_ref() {
            value["configured"] = written_json(written);
        }
    });
    value
}

fn proposal_value(proposal: &Proposal) -> Value {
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
    if out.is_rich() {
        return plan(out, proposal);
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

/// How many of something, said with its word: `2 packages`.
fn count(count: usize, one: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        count => format!("{count} {one}s"),
    }
}

/// The changes of a proposal or of what was applied, each under what it is:
/// installed new, moved to another version, or removed.
fn sorted(changes: &[PackageChange]) -> [Vec<&PackageChange>; 3] {
    let mut sorted: [Vec<&PackageChange>; 3] = Default::default();
    for change in changes {
        let at = match (change.from(), change.to()) {
            (None, _) => 0,
            (Some(_), Some(_)) => 1,
            (Some(_), None) => 2,
        };
        sorted[at].push(change);
    }
    sorted
}

/// A change of version, as it is said to a person: `0.8.0 → 0.9.1`, or for
/// another build of one release, the release and the day the build is of.
fn moved(out: &Out, from: &orbital::Version, to: &orbital::Version) -> String {
    let arrow = out.mark(Mark::To);
    match from.same_release(to) {
        true => format!(
            "{} {arrow} {} {}",
            out.faint(&from.release().to_string()),
            out.accent(&to.release().to_string()),
            out.faint(&format!("built {}", out.built(to)))
        ),
        false => format!(
            "{} {arrow} {}",
            out.faint(&from.release().to_string()),
            out.accent(&to.release().to_string())
        ),
    }
}

/// A proposal, laid out for a person at a terminal: what would be installed,
/// updated and removed, each under its own heading, and what would be
/// fetched.
fn plan(out: &Out, proposal: &Proposal) -> String {
    let changes = proposal.changes();
    let [installs, updates, removals] = sorted(&changes);
    // one that is installed because another needs it is said to be
    let dependency = |name: &orbital::PackageName| {
        proposal.operations().iter().any(|operation| {
            operation.change == Change::Install
                && operation.package.name() == name
                && !operation.requested
        })
    };
    let named = |name: &orbital::PackageName| out.name(name.name.as_str());
    let mut lines = Vec::new();
    let mut section = |title: &str, rows: Vec<Vec<String>>| {
        if rows.is_empty() {
            return;
        }
        lines.push(format!(
            "\n  {} {}",
            out.name(title),
            out.faint(&count(rows.len(), "package"))
        ));
        // under its heading, and in from it
        for row in out.table(&["", "", ""], rows).lines() {
            lines.push(format!("  {row}"));
        }
    };
    section(
        "Install",
        installs
            .iter()
            .map(|change| {
                let mut why = out.faint(change.name().publisher.as_str());
                if dependency(change.name()) {
                    why.push_str(&out.faint(" · dependency"));
                }
                vec![
                    format!("{} {}", out.mark(Mark::Add), named(change.name())),
                    out.accent(
                        &change
                            .to()
                            .map(|to| to.release().to_string())
                            .unwrap_or_default(),
                    ),
                    why,
                ]
            })
            .collect(),
    );
    section(
        "Update",
        updates
            .iter()
            .filter_map(|change| {
                let (from, to) = (change.from()?, change.to()?);
                Some(vec![
                    format!(
                        "{} {}",
                        out.mark(if to < from { Mark::Down } else { Mark::Up }),
                        named(change.name())
                    ),
                    moved(out, from, to),
                    out.faint(change.name().publisher.as_str()),
                ])
            })
            .collect(),
    );
    section(
        "Remove",
        removals
            .iter()
            .map(|change| {
                vec![
                    format!("{} {}", out.mark(Mark::Remove), named(change.name())),
                    change
                        .from()
                        .map(|from| from.release().to_string())
                        .unwrap_or_default(),
                    out.faint(change.name().publisher.as_str()),
                ]
            })
            .collect(),
    );
    let size: u64 = proposal.fetch().iter().map(|fetch| fetch.size).sum();
    let mut after = Vec::new();
    if !proposal.fetch().is_empty() {
        after.push(format!("Download {}", bytes(size)));
    }
    for mark in proposal.marks() {
        after.push(match mark.requested {
            true => format!("{} will be marked as requested", mark.name),
            false => format!("{} will be marked as no longer requested", mark.name),
        });
    }
    if !after.is_empty() {
        lines.push(String::new());
        for line in after {
            lines.push(format!("  {}", out.faint(&line)));
        }
    }
    lines.push(String::new());
    lines.join("\n").trim_start_matches('\n').to_string()
}

/// What a change did, laid out for a person at a terminal: a line for what
/// was installed, one for what was updated and one for what was removed.
fn result(out: &Out, changes: &[PackageChange]) -> Vec<String> {
    let [installs, updates, removals] = sorted(changes);
    let named = |change: &PackageChange| out.name(change.name().name.as_str());
    let mut lines = Vec::new();
    let mut say = |did: &str, said: Vec<String>| {
        if !said.is_empty() {
            lines.push(format!("{} {did} {}", out.mark(Mark::Ok), said.join(", ")));
        }
    };
    say(
        "Installed",
        installs
            .iter()
            .map(|change| {
                format!(
                    "{} {}",
                    named(change),
                    change
                        .to()
                        .map(|to| to.release().to_string())
                        .unwrap_or_default()
                )
            })
            .collect(),
    );
    say(
        "Updated",
        updates
            .iter()
            .filter_map(|change| {
                Some(format!(
                    "{} {}",
                    named(change),
                    moved(out, change.from()?, change.to()?)
                ))
            })
            .collect(),
    );
    say(
        "Removed",
        removals
            .iter()
            .map(|change| {
                format!(
                    "{} {}",
                    named(change),
                    change
                        .from()
                        .map(|from| from.release().to_string())
                        .unwrap_or_default()
                )
            })
            .collect(),
    );
    lines
}

/// Show a proposal and say nothing is done: `plan`.
fn show(out: &Out, proposal: &Proposal) {
    out.say(proposal_json(proposal), |out| proposal_text(out, proposal));
}

/// Show a person the change a proposal is, before it is applied: a program
/// is told it once, with what applying it did.
fn show_change(out: &Out, proposal: &Proposal) {
    if !out.is_json() {
        crate::progress::settle();
        // set off from what was said of getting ready, where anything was
        if out.is_rich() && crate::progress::said() {
            println!();
        }
        println!("{}", proposal_text(out, proposal));
    }
}

/// Show a proposal, ask, and apply it.
fn carry_out(cli: &Cli, out: &Out, orbital: &mut Orbital, proposal: &Proposal) -> Result<()> {
    if proposal.is_noop() {
        configure_after(orbital)?;
        // as a change that was applied is said, with nothing in it
        let mut value = proposal_json(proposal);
        value["transaction"] = Value::Null;
        value["marked"] = json!([]);
        out.did(value, |_| "Nothing to do".to_string());
        say_configured(out);
        return Ok(());
    }
    show_change(out, proposal);
    confirm(out, cli.yes, "Proceed?")?;
    let applied = orbital.apply(proposal)?;
    // What was applied stays applied where configuring fails: that is said
    // after what was done is, and is the error.
    let configured = configure_after(orbital);
    done(out, proposal, &applied);
    configured?;
    say_configured(out);
    Ok(())
}

/// Say to a person what configuring wrote, where the tree was configured
/// after what was applied: a program has it with what was applied.
fn say_configured(out: &Out) {
    CONFIGURED.with(|kept| {
        if let (Some(written), false) = (kept.borrow().as_ref(), out.is_json()) {
            println!("{}", written_text(out, written, false));
        }
    });
}

/// Say what was applied.
fn done(out: &Out, proposal: &Proposal, applied: &Applied) {
    out.say(applied_json(proposal, applied), |out| {
        applied_text(out, applied)
    });
}

/// What was applied, as a program reads it: the proposal, the transaction
/// that did it, and what was marked.
fn applied_json(proposal: &Proposal, applied: &Applied) -> Value {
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
    value
}

/// What was applied, as a person reads it.
fn applied_text(out: &Out, applied: &Applied) -> String {
    match (&applied.transaction, out.is_rich()) {
        (Some(id), true) => {
            let mut lines = result(out, &applied.changes());
            lines.push(String::new());
            lines.push(format!("  {}", out.faint(&format!("Transaction {id}"))));
            lines.push(format!(
                "  {}",
                out.faint(&format!("Undo with: ops transaction reverse {id}"))
            ));
            lines.join("\n")
        }
        (None, true) => format!("{} Done", out.mark(Mark::Ok)),
        (Some(id), false) => format!("{} transaction {id}", out.good("Done:")),
        (None, false) => out.good("Done"),
    }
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
    let mut rows = vec![vec!["version".to_string(), out.version(&header.version)]];
    if out.is_rich() {
        rows.push(vec!["built".to_string(), out.built(&header.version)]);
    }
    rows.extend([
        vec!["publisher".to_string(), header.publisher.to_string()],
        vec!["platform".to_string(), header.platform().to_string()],
    ]);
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
    // to a person the name is said over what is said of it, and each of
    // those has its name faint beside it; to a pipe it heads the columns
    let mut tables = match out.is_rich() {
        true => {
            let rows = rows
                .into_iter()
                .map(|row| {
                    let mut cells = row.into_iter();
                    let field = out.faint(&cells.next().unwrap_or_default());
                    std::iter::once(field).chain(cells).collect()
                })
                .collect();
            vec![format!(
                "{}\n{}",
                out.name(&name),
                out.table(&["", ""], rows)
            )]
        }
        false => vec![out.table(&["package", &name], rows)],
    };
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

/// What a package has, for JSON: each directory, file, link and template, a
/// file with its size, a link with what it points to, and a template with its
/// name and the file it is made from.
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
                orbital::Action::Template(template) => {
                    json!({"kind": "template", "path": path, "size": null, "target": null, "name": template.name, "source": template.source.to_string()})
                }
                orbital::Action::Signature(_) => return None,
            })
        })
        .collect();
    json!({"package": manifest.id().to_string(), "contents": contents})
}

/// What a package has, a line each: a file with its size, a link with what
/// it points to, and a template with its name and the file it is made from.
fn contents_text(out: &Out, manifest: &orbital::Manifest) -> String {
    manifest
        .contents()
        .filter_map(|action| {
            let path = action.path()?;
            let kind = |kind: &str| out.faint(&format!("{kind:<8}"));
            Some(match action {
                orbital::Action::Dir(_) => format!("{} {path}", kind("dir")),
                orbital::Action::File(file) => {
                    format!("{} {path} {}", kind("file"), out.faint(&bytes(file.size)))
                }
                orbital::Action::SymLink(link) => {
                    format!("{} {path} -> {}", kind("symlink"), link.target)
                }
                orbital::Action::Template(template) => {
                    format!(
                        "{} {path} {} <- {}",
                        kind("template"),
                        template.name,
                        template.source
                    )
                }
                orbital::Action::Signature(_) => return None,
            })
        })
        .collect::<Vec<_>>()
        .join("\n")
}
