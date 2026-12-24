//! The commands that are about a package's file, and the keys one is signed
//! with.

use super::parse;
use crate::{
    Failure, Result,
    cli::{self, Cli},
    out::{Out, bytes},
};
use orbital::{
    Action, BuildTime, Platform,
    archive::Archive,
    build::{Builder, Defaults, Undeclared},
    engine::{Online, foundation::validate},
    opkgfile,
    opki::{Certificate, Domain, PrivateKey},
    tree::{Existing, KeyStore, user_dir},
};
use serde_json::json;
use std::{
    fs::File,
    path::{Path, PathBuf},
};
use time::OffsetDateTime;

fn opened(path: &Path) -> Result<Archive<File>> {
    Ok(Archive::open(File::open(path)?)?)
}

/// The key a publisher's packages are signed with, which the key store has.
fn key_of(publisher: &Domain) -> Result<PrivateKey> {
    let stored = match KeyStore::open(&user_dir()?)? {
        Some(store) => store.get(publisher)?,
        None => None,
    };
    stored.map(|stored| stored.key).ok_or_else(|| {
        Failure::Usage(format!(
            "no signing key found for {publisher}: import one with `ops keypair import`"
        ))
    })
}

/// Sign the archive at `path`, in its place.
fn sign(path: &Path) -> Result<()> {
    let mut archive = opened(path)?;
    let key = key_of(&archive.manifest().header().publisher)?;
    let dir = path.parent().filter(|dir| !dir.as_os_str().is_empty());
    let mut staged = tempfile::NamedTempFile::new_in(dir.unwrap_or(Path::new(".")))?;
    archive.sign(&key, OffsetDateTime::now_utc(), staged.as_file_mut())?;
    staged
        .persist(path)
        .map_err(|error| Failure::from(error.error))?;
    Ok(())
}

pub fn opkg(_: &Cli, out: &Out, command: &cli::Opkg) -> Result<()> {
    match command {
        cli::Opkg::Build {
            file,
            target_path,
            output_path,
            os,
            arch,
            restrict,
            sign: signed,
        } => {
            let machine = Platform::current();
            let platform = match (os, arch, machine) {
                (None, None, Some(machine)) => machine,
                (os, arch, machine) => {
                    let missing = || {
                        Failure::Usage(
                            "this machine's platform is not supported: specify `--os` and `--arch`"
                                .to_string(),
                        )
                    };
                    Platform::new(
                        match os {
                            Some(os) => parse(os)?,
                            None => machine.ok_or_else(missing)?.os(),
                        },
                        match arch {
                            Some(arch) => parse(arch)?,
                            None => machine.ok_or_else(missing)?.arch(),
                        },
                    )?
                }
            };
            let built_at = BuildTime::try_from(OffsetDateTime::now_utc())?;
            let spec = opkgfile::load(file, &opkgfile::Options::new(platform, built_at))?;
            // what goes in is beside the Opkgfile, unless it is said where
            let root: PathBuf = match target_path {
                Some(path) => path.clone(),
                None => file
                    .parent()
                    .filter(|dir| !dir.as_os_str().is_empty())
                    .unwrap_or(Path::new("."))
                    .join("dist"),
            };
            let undeclared = match restrict {
                true => Undeclared::Leave,
                false => Undeclared::Include,
            };
            let builder = Builder::from_spec(spec, &root, &Defaults::default(), undeclared)?;
            std::fs::create_dir_all(output_path)?;
            let (manifest, path) = builder.write_into(output_path)?;
            if *signed {
                sign(&path)?;
            }
            out.say(
                json!({"package": manifest.id().to_string(), "archive": path.display().to_string(), "signed": signed}),
                |out| format!("Built {} at {}",out.name(&manifest.id().to_string()), path.display()),
            );
            Ok(())
        }
        cli::Opkg::Sign { archive } => {
            sign(archive)?;
            let manifest = opened(archive)?.manifest().clone();
            out.say(
                json!({"package": manifest.id().to_string(), "signatures": manifest.signatures().count()}),
                |out| format!("Signed {}",out.name(&manifest.id().to_string())),
            );
            Ok(())
        }
        cli::Opkg::Info { archive } => {
            let manifest = opened(archive)?.manifest().clone();
            let header = manifest.header();
            let signers: Vec<String> = manifest
                .signatures()
                .map(|signature| signature.key_id().to_string())
                .collect();
            out.say(
                json!({
                    "package": manifest.id().to_string(),
                    "platform": manifest.platform().to_string(),
                    "summary": header.summary,
                    "license": header.license,
                    "signed_by": signers,
                }),
                |out| {
                    let mut lines = vec![
                        format!(
                            "{} {}",
                            out.name(&header.package_name().to_string()),
                            header.version
                        ),
                        format!("platform: {}", manifest.platform()),
                    ];
                    if !header.summary.is_empty() {
                        lines.push(header.summary.clone());
                    }
                    match signers.is_empty() {
                        true => lines.push(out.note("not signed")),
                        false => lines.push(format!("signed by: {}", signers.join(", "))),
                    }
                    lines.join("\n")
                },
            );
            Ok(())
        }
        cli::Opkg::Contents { archive } => {
            let manifest = opened(archive)?.manifest().clone();
            let rows: Vec<(&str, String, u64)> = manifest
                .contents()
                .filter_map(|action| {
                    let (kind, size) = match action {
                        Action::Dir(_) => ("dir", 0),
                        Action::File(file) => ("file", file.size),
                        Action::SymLink(_) => ("symlink", 0),
                        Action::Signature(_) => return None,
                    };
                    Some((kind, action.path()?.to_string(), size))
                })
                .collect();
            out.say(
                json!({"package": manifest.id().to_string(), "contents": rows.iter().map(|(kind, path, size)| json!({"kind": kind, "path": path, "size": size})).collect::<Vec<_>>()}),
                |out| {
                    rows.iter()
                        .map(|(kind, path, size)| match *kind {
                            "file" => format!("{} {path} {}", out.faint(&format!("{kind:<7}")), out.faint(&bytes(*size))),
                            _ => format!("{} {path}", out.faint(&format!("{kind:<7}"))),
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                },
            );
            Ok(())
        }
        cli::Opkg::Extract { archive, output } => {
            let mut opened = opened(archive)?;
            opened.extract(output)?;
            out.say(json!({"extracted": output.display().to_string()}), |_| {
                format!("Extracted to {}", output.display())
            });
            Ok(())
        }
        cli::Opkg::Validate { archive } => {
            let id = validate(&Online::new()?, archive, OffsetDateTime::now_utc())?;
            out.say(json!({"valid": id.to_string()}), |out| {
                format!(
                    "{} {id} is intact and signed by its publisher",
                    out.good("Valid:")
                )
            });
            Ok(())
        }
    }
}

/// What is at a path, or in a variable of the environment.
fn given(text: &str, env: bool) -> Result<String> {
    match env {
        true => std::env::var(text)
            .map_err(|_| Failure::Usage(format!("environment variable {text} is not set"))),
        false => Ok(std::fs::read_to_string(text)?),
    }
}

pub fn keypair(_: &Cli, out: &Out, command: &cli::Keypair) -> Result<()> {
    match command {
        cli::Keypair::Import {
            certificate,
            key,
            env,
            replace,
        } => {
            let certificate =
                Certificate::from_pem(&given(certificate, *env)?).map_err(orbital::Error::from)?;
            let key =
                PrivateKey::from_pkcs8_pem(&given(key, *env)?).map_err(orbital::Error::from)?;
            let existing = match replace {
                true => Existing::Replace,
                false => Existing::Keep,
            };
            let kept =
                KeyStore::open_or_create(&user_dir()?)?.import(&certificate, &key, existing)?;
            out.say(
                json!({"publisher": kept.publisher.to_string(), "key": kept.key_id.to_string()}),
                |out| {
                    format!(
                        "Imported signing key {} for {}",
                        kept.key_id,
                        out.name(kept.publisher.as_str())
                    )
                },
            );
            Ok(())
        }
        cli::Keypair::List => {
            let kept = match KeyStore::open(&user_dir()?)? {
                Some(store) => store.list()?,
                None => Vec::new(),
            };
            out.say(
                json!({"keys": kept.iter().map(|one| json!({
                    "publisher": one.publisher.to_string(),
                    "key": one.key_id.to_string(),
                    "name": one.name,
                    "not_after": one.not_after.unix_timestamp(),
                })).collect::<Vec<_>>()}),
                |out| {
                    let rows = kept
                        .iter()
                        .map(|one| {
                            vec![
                                out.name(one.publisher.as_str()),
                                one.key_id.to_string(),
                                one.name.clone(),
                                one.not_after.date().to_string(),
                            ]
                        })
                        .collect();
                    match kept.is_empty() {
                        true => "No signing keys in the key store".to_string(),
                        false => out.table(&["publisher", "key", "name", "expires"], rows),
                    }
                },
            );
            Ok(())
        }
        cli::Keypair::Remove { publisher } => {
            let publisher: Domain = publisher
                .parse()
                .map_err(|error: orbital::opki::Error| Failure::Usage(error.to_string()))?;
            match KeyStore::open(&user_dir()?)? {
                Some(mut store) => store.remove(&publisher)?,
                None => {
                    return Err(Failure::Usage(format!(
                        "no signing key found for {publisher}"
                    )));
                }
            }
            out.say(json!({"removed": publisher.to_string()}), |out| {
                format!(
                    "Deleted the signing key for {}",
                    out.name(publisher.as_str())
                )
            });
            Ok(())
        }
    }
}
