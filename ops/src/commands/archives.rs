//! The commands that are about a package's file, and the keys one is signed
//! with.

use super::{contents_json, contents_text, header_json, header_tables, parse};
use crate::{
    Failure, Result,
    cli::{self, Cli},
    out::Out,
    prompt::confirm,
};
use orbital::{
    BuildTime, Platform,
    archive::Archive,
    build::{Builder, Defaults, Undeclared},
    engine::{Online, foundation::verify_archive},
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
    // as the archive was: what is staged is the user's alone until it is
    // given the permissions of the one it takes the place of
    staged
        .as_file()
        .set_permissions(std::fs::metadata(path)?.permissions())?;
    staged.as_file().sync_all()?;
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
            out.did(
                json!({"package": manifest.id().to_string(), "archive": path.display().to_string(), "signed": signed}),
                |out| format!("Built {} at {}",out.name(&manifest.id().to_string()), path.display()),
            );
            Ok(())
        }
        cli::Opkg::Sign { archive } => {
            sign(archive)?;
            let manifest = opened(archive)?.manifest().clone();
            out.did(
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
            let mut said = header_json(header);
            said["signed_by"] = json!(signers);
            out.say(said, |out| {
                let signed = match signers.is_empty() {
                    true => "not signed".to_string(),
                    false => signers.join(", "),
                };
                header_tables(out, header, vec![("signed by", signed)])
            });
            Ok(())
        }
        cli::Opkg::Dump { archive } => {
            let manifest = opened(archive)?.manifest().clone();
            // as the archive has it, its fields in the order they are
            // written in: laid out for a person, and as it is for a program
            let stored = manifest.to_json();
            match out.is_json() {
                true => println!("{stored}"),
                false => println!("{}", crate::out::indented(&stored)),
            }
            Ok(())
        }
        cli::Opkg::Contents { archive } => {
            let manifest = opened(archive)?.manifest().clone();
            out.say(contents_json(&manifest), |out| {
                contents_text(out, &manifest)
            });
            Ok(())
        }
        cli::Opkg::Extract { archive, output } => {
            let mut opened = opened(archive)?;
            opened.extract(output)?;
            out.did(json!({"extracted": output.display().to_string()}), |_| {
                format!("Extracted to {}", output.display())
            });
            Ok(())
        }
        cli::Opkg::Verify { archive } => {
            let id = verify_archive(&Online::new()?, archive, OffsetDateTime::now_utc())?;
            out.did(json!({"valid": id.to_string()}), |out| {
                match out.is_rich() {
                    true => format!("{id} is intact and signed by its publisher"),
                    false => format!(
                        "{} {id} is intact and signed by its publisher",
                        out.good("Valid:")
                    ),
                }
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

pub fn keypair(cli: &Cli, out: &Out, command: &cli::Keypair) -> Result<()> {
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
            out.did(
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
                // asked only where there is a key to delete
                Some(mut store) => {
                    if store.list()?.iter().any(|one| one.publisher == publisher) {
                        confirm(
                            out,
                            cli.yes,
                            &format!(
                                "Delete the signing key for {publisher}? It cannot be recovered."
                            ),
                        )?;
                    }
                    store.remove(&publisher)?
                }
                None => {
                    return Err(Failure::Usage(format!(
                        "no signing key found for {publisher}"
                    )));
                }
            }
            out.did(json!({"removed": publisher.to_string()}), |out| {
                format!(
                    "Deleted the signing key for {}",
                    out.name(publisher.as_str())
                )
            });
            Ok(())
        }
    }
}
