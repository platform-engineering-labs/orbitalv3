//! The commands that are about the transactions of a tree.

use super::{carry_out, changing, parse, reading, requirement_parts};
use crate::{
    Failure, Result,
    cli::{self, Cli},
    out::Out,
};
use orbital::{
    solve::{Dependents, Job},
    tree::{Change, TransactionId},
};
use serde_json::json;

/// When a transaction was started, which its id says: as
/// `2026-12-28T17:15:38Z`.
fn started(id: &TransactionId) -> String {
    let at = time::OffsetDateTime::from_unix_timestamp(id.millis().div_euclid(1_000))
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        at.date(),
        at.hour(),
        at.minute(),
        at.second()
    )
}

/// What a transaction was asked to do, a line for each job.
fn asked(jobs: &[Job]) -> Vec<String> {
    jobs.iter()
        .map(|job| match job {
            Job::Install(requirement) => {
                let (_, package, version) = requirement_parts(requirement);
                format!("install {package} {version}")
                    .trim_end()
                    .to_string()
            }
            Job::Remove { name, dependents } => match dependents {
                Dependents::Remove => format!("remove {name} and its dependents"),
                Dependents::Keep => format!("remove {name}"),
            },
            Job::Update(name) => format!("update {name}"),
            Job::Upgrade => "update all".to_string(),
        })
        .collect()
}

/// The transaction that was named, or the one that did not finish.
fn unfinished(orbital: &orbital::engine::Orbital, id: &Option<String>) -> Result<TransactionId> {
    match id {
        Some(id) => parse(id),
        None => orbital
            .unfinished()?
            .ok_or_else(|| Failure::Usage("the tree has no unfinished transaction".to_string())),
    }
}

pub fn run(cli: &Cli, out: &Out, command: &cli::Transaction) -> Result<()> {
    match command {
        cli::Transaction::List => {
            let listed = reading(cli, out)?.transactions()?;
            out.say(
                json!({"transactions": listed.iter().map(|(id, status)| json!({"id": id.to_string(), "started": started(id), "status": status.as_str()})).collect::<Vec<_>>()}),
                |out| {
                    let rows = listed
                        .iter()
                        .map(|(id, status)| vec![id.to_string(), started(id), status.to_string()])
                        .collect();
                    match listed.is_empty() {
                        true => "No transactions".to_string(),
                        false => out.table(&["transaction", "started", "status"], rows),
                    }
                },
            );
            Ok(())
        }
        cli::Transaction::Show { id } => {
            let transaction = reading(cli, out)?.transaction(&parse(id)?)?;
            out.say(
                json!({
                    "id": transaction.id.to_string(),
                    "started": started(&transaction.id),
                    "status": transaction.status.as_str(),
                    "jobs": asked(&transaction.jobs),
                    "reverses": transaction.reverses.map(|id| id.to_string()),
                    "operations": transaction.operations.iter().map(|operation| json!({
                        "change": operation.change.as_str(),
                        "package": operation.package.to_string(),
                        "done": operation.done,
                    })).collect::<Vec<_>>(),
                }),
                |out| {
                    let mut lines = vec![format!(
                        "{} {}",
                        out.name(&transaction.id.to_string()),
                        transaction.status
                    )];
                    lines.push(format!("started {}", started(&transaction.id)));
                    if let Some(reversed) = &transaction.reverses {
                        lines.push(format!("reverses {reversed}"));
                    }
                    for job in asked(&transaction.jobs) {
                        lines.push(format!("asked to {job}"));
                    }
                    let rows = transaction
                        .operations
                        .iter()
                        .map(|operation| {
                            vec![
                                match operation.change {
                                    Change::Install => out.good("install"),
                                    Change::Remove => out.bad("remove"),
                                },
                                operation.package.to_string(),
                                match operation.done {
                                    true => "done".to_string(),
                                    false => out.note("pending"),
                                },
                            ]
                        })
                        .collect();
                    lines.push(out.table(&["", "package", ""], rows));
                    lines.join("\n")
                },
            );
            Ok(())
        }
        cli::Transaction::Retry { id } => {
            let mut orbital = changing(cli, out)?;
            let id = unfinished(&orbital, id)?;
            orbital.retry(&id)?;
            out.did(json!({"finished": id.to_string()}), |out| {
                match out.is_rich() {
                    true => format!("Finished transaction {id}"),
                    false => format!("{} transaction {id}", out.good("Finished:")),
                }
            });
            Ok(())
        }
        cli::Transaction::Abandon { id } => {
            let mut orbital = changing(cli, out)?;
            let id = unfinished(&orbital, id)?;
            orbital.abandon(&id)?;
            out.did(json!({"abandoned": id.to_string()}), |_| {
                format!("Abandoned transaction {id}; the tree was left as it is")
            });
            Ok(())
        }
        cli::Transaction::Reverse { id } => {
            let mut orbital = changing(cli, out)?;
            let proposal = orbital.propose_reversal(&parse(id)?)?;
            carry_out(cli, out, &mut orbital, &proposal)
        }
    }
}
