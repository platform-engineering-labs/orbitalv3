//! Programs that are fetched before there is an `ops` to open a package:
//! putting one where it is fetched from, and its signature in the
//! publisher's DNS. The rules are in `Design.md`, under "Programs that are
//! fetched before there is an `ops`".

use super::parse;
use crate::{
    Failure, Result,
    cli::{self, Cli},
    out::Out,
};
use opki::{
    Digest, Domain, Signer,
    dns::{self, Change, Resolver, Route53, Signed, TxtBackend},
};
use orbital::{
    Arch, Os, Platform,
    repository::{
        AzureCredentials, AzureStore, FsStore, GcsCredentials, GcsStore, ObjectKey, S3Credentials,
        S3Store, Store,
    },
    tree::{KeyStore, user_dir},
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

/// How long a resolver may keep a signature record, in seconds.
const TTL: u32 = 300;

fn usage(why: impl Into<String>) -> Failure {
    Failure::Usage(why.into())
}

fn opki_error(error: opki::Error) -> Failure {
    Failure::Orbital(error.into())
}

/// The platform a program is for, read from the program: an ELF file is for
/// Linux and a Mach-O file for macOS, and each says its processor.
pub fn platform_of(path: &Path) -> Result<Platform> {
    let mut head = [0u8; 20];
    let read = File::open(path)?.read(&mut head)?;
    let head = &head[..read];
    let unknown = || {
        usage(format!(
            "cannot detect the platform of {}: it is not an ELF or Mach-O binary for a single supported platform. Specify the platform with `--platform`",
            path.display()
        ))
    };
    let (os, arch) = match head {
        // ELF: its machine is at 18, in the order of bytes that 5 says
        [0x7f, b'E', b'L', b'F', _, order, ..] if head.len() >= 20 => {
            let machine = match order {
                1 => u16::from_le_bytes([head[18], head[19]]),
                2 => u16::from_be_bytes([head[18], head[19]]),
                _ => return Err(unknown()),
            };
            let arch = match machine {
                62 => Arch::X8664,
                183 => Arch::Arm64,
                _ => return Err(unknown()),
            };
            (Os::Linux, arch)
        }
        // Mach-O, 64-bit: its processor is at 4
        [0xcf, 0xfa, 0xed, 0xfe, ..] if head.len() >= 8 => {
            let arch = match u32::from_le_bytes([head[4], head[5], head[6], head[7]]) {
                0x0100_000c => Arch::Arm64,
                0x0100_0007 => Arch::X8664,
                _ => return Err(unknown()),
            };
            (Os::Darwin, arch)
        }
        _ => return Err(unknown()),
    };
    Ok(Platform::new(os, arch)?)
}

/// A plain version, as three numbers: `1.4.0`, with or without a `v`.
fn plain(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.strip_prefix('v').unwrap_or(version).split('.');
    let mut number = || -> Option<u64> {
        let part = parts.next()?;
        let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        (digits && (part == "0" || !part.starts_with('0'))).then(|| part.parse().ok())?
    };
    let numbers = [number()?, number()?, number()?];
    parts.next().is_none().then_some(numbers)
}

/// Where programs are put, and where they are fetched from.
struct Place {
    store: Box<dyn Store>,
    /// Where they are fetched from, without a `/` at its end.
    url: String,
}

impl Place {
    /// The place `to` says, fetched from `url` or from what follows from
    /// `to`: a bucket that is named for the host that serves it.
    fn new(to: &str, url: Option<&str>) -> Result<Place> {
        let to = to.trim_end_matches('/');
        let (store, follows): (Box<dyn Store>, String) = match to.split_once("://") {
            Some(("s3", rest)) => (
                Box::new(S3Store::new(to, S3Credentials::Ambient)?),
                format!("https://{rest}"),
            ),
            Some(("gs", rest)) => (
                Box::new(GcsStore::new(to, GcsCredentials::Ambient)?),
                format!("https://{rest}"),
            ),
            // a container is served by its storage account
            Some(("az", rest)) => {
                let (account, path) = rest.split_once('/').unwrap_or((rest, ""));
                (
                    Box::new(AzureStore::new(to, AzureCredentials::Ambient)?),
                    format!("https://{account}.blob.core.windows.net/{path}"),
                )
            }
            Some(("file", rest)) => (
                Box::new(FsStore::new(rest.strip_prefix("localhost").unwrap_or(rest))),
                to.to_string(),
            ),
            _ => {
                return Err(usage(format!(
                    "invalid destination {to}: expected an s3://, gs://, az:// or file:// address"
                )));
            }
        };
        Ok(Place {
            store,
            url: url.map_or(follows, |url| url.trim_end_matches('/').to_string()),
        })
    }

    fn key(platform: Platform, name: &str, version: &str) -> Result<ObjectKey> {
        Ok(ObjectKey::new(format!("{platform}/{name}@{version}"))?)
    }

    fn uri(&self, key: &ObjectKey) -> String {
        format!("{}/{key}", self.url)
    }

    /// The key of what is fetched from `uri`, if it is of this place.
    fn key_of(&self, uri: &str) -> Option<ObjectKey> {
        let rest = uri.strip_prefix(&self.url)?.strip_prefix('/')?;
        ObjectKey::new(rest).ok()
    }
}

/// The publisher that was said, or the one whose key is kept where there is
/// one, and the key.
fn signer(publisher: Option<&str>) -> Result<(Domain, Signer)> {
    let Some(store) = KeyStore::open(&user_dir()?)? else {
        return Err(usage(
            "the key store has no signing keys: import one with `ops keypair import`",
        ));
    };
    let publisher: Domain = match publisher {
        Some(said) => said.parse().map_err(opki_error)?,
        None => match store.list()?.as_slice() {
            [only] => only.publisher.clone(),
            [] => {
                return Err(usage(
                    "the key store has no signing keys: import one with `ops keypair import`",
                ));
            }
            _ => {
                return Err(usage(
                    "the key store has keys for more than one publisher: specify one with `--publisher`",
                ));
            }
        },
    };
    let Some(stored) = store.get(&publisher)? else {
        return Err(usage(format!(
            "no signing key found for {publisher}: import one with `ops keypair import`"
        )));
    };
    Ok((publisher, Signer::new(stored.key)))
}

fn publisher_of(publisher: Option<&str>) -> Result<Domain> {
    match publisher {
        Some(said) => said.parse().map_err(opki_error),
        None => Ok(signer(None)?.0),
    }
}

/// The versions the records of a name are of, the newest first, each with
/// the records' URIs. A record whose version is not plain is not one of
/// these, and is left alone.
fn versions(signed: &[Signed]) -> Vec<(String, Vec<String>)> {
    let mut by: BTreeMap<[u64; 3], (String, Vec<String>)> = BTreeMap::new();
    for one in signed {
        if let Some(version) = one.tags.get("ver")
            && let Some(numbers) = plain(version)
        {
            by.entry(numbers)
                .or_insert_with(|| (version.clone(), Vec::new()))
                .1
                .push(one.uri.clone());
        }
    }
    by.into_values().rev().collect()
}

/// The records that are published for a name, as the provider has them.
async fn published<B: TxtBackend>(
    backend: &B,
    authority: &Domain,
    name: &str,
) -> Result<Vec<Signed>> {
    let at = dns::sig_name(authority, name).map_err(opki_error)?;
    let sets = backend.list(&at).await.map_err(opki_error)?;
    match sets.into_iter().find(|set| set.name == at) {
        Some(set) => dns::parse_signed(&set).map_err(opki_error),
        None => Ok(Vec::new()),
    }
}

async fn apply<B: TxtBackend>(backend: &B, changes: &[Change]) -> Result<()> {
    match changes.is_empty() {
        true => Ok(()),
        false => backend.apply(changes).await.map_err(opki_error),
    }
}

/// Publish the signatures of some builds of a name, in one change.
pub async fn publish_records<B: TxtBackend>(
    backend: &B,
    authority: &Domain,
    name: &str,
    signed: &[Signed],
) -> Result<()> {
    let changes = dns::plan_signed(backend, authority, name, signed, TTL)
        .await
        .map_err(opki_error)?;
    apply(backend, &changes).await
}

/// Withdraw the records of every version of a name that `gone` takes, and
/// give the URIs they pointed at: the programs to delete, once their records
/// are gone.
pub async fn withdraw_records<B: TxtBackend>(
    backend: &B,
    authority: &Domain,
    name: &str,
    gone: impl Fn(usize, &str) -> bool,
) -> Result<Vec<(String, Vec<String>)>> {
    let listed = versions(&published(backend, authority, name).await?);
    let withdrawn: Vec<(String, Vec<String>)> = listed
        .into_iter()
        .enumerate()
        .filter(|(place, (version, _))| gone(*place, version))
        .map(|(_, of)| of)
        .collect();
    let uris: Vec<String> = withdrawn
        .iter()
        .flat_map(|(_, uris)| uris.clone())
        .collect();
    if !uris.is_empty() {
        let changes = dns::plan_withdrawn(backend, authority, name, &uris)
            .await
            .map_err(opki_error)?;
        apply(backend, &changes).await?;
    }
    Ok(withdrawn)
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

/// Delete the programs that withdrawn records pointed at, where they are of
/// this place.
fn delete(place: &Place, withdrawn: &[(String, Vec<String>)]) -> Result<()> {
    for uri in withdrawn.iter().flat_map(|(_, uris)| uris) {
        if let Some(key) = place.key_of(uri) {
            place.store.delete(&key)?;
        }
    }
    Ok(())
}

pub fn run(_: &Cli, out: &Out, command: &cli::Bootstrap) -> Result<()> {
    match command {
        cli::Bootstrap::Publish {
            files,
            name,
            version,
            to,
            url,
            keep,
            publisher,
            platform,
            dry_run,
        } => {
            let version = version.strip_prefix('v').unwrap_or(version);
            if plain(version).is_none() {
                return Err(usage(format!(
                    "invalid version {version:?}: `ops bootstrap publish` only accepts versions of the form major.minor.patch"
                )));
            }
            if platform.is_some() && files.len() != 1 {
                return Err(usage("`--platform` can only be used with a single binary"));
            }
            let place = Place::new(to, url.as_deref())?;
            let mut builds: Vec<(Platform, &PathBuf, ObjectKey, String)> = Vec::new();
            for file in files {
                let platform = match platform {
                    Some(said) => parse(said)?,
                    None => platform_of(file)?,
                };
                if builds.iter().any(|(other, ..)| *other == platform) {
                    return Err(usage(format!(
                        "more than one binary was given for {platform}"
                    )));
                }
                let key = Place::key(platform, name, version)?;
                let uri = place.uri(&key);
                builds.push((platform, file, key, uri));
            }
            // the same whether it was published or would be: a dry run says
            // that it is one
            let said = |dry_run: bool| {
                json!({ "published": builds.iter().map(|(platform, file, _, uri)| json!({
                    "platform": platform.to_string(),
                    "file": file.display().to_string(),
                    "uri": uri,
                })).collect::<Vec<_>>(), "name": name, "version": version, "dry_run": dry_run, "withdrawn": [] })
            };
            if *dry_run {
                out.say(said(true), |_| {
                    builds
                        .iter()
                        .map(|(platform, file, _, uri)| {
                            format!("{platform}: would publish {} at {uri}", file.display())
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                });
                return Ok(());
            }
            let (publisher, signer) = signer(publisher.as_deref())?;
            if !out.is_json() {
                for (platform, _, _, uri) in &builds {
                    eprintln!("{platform}: {uri}");
                }
            }
            // every program is put where it is fetched from, and then the
            // signatures of all of them are published in one change
            let mut signed = Vec::new();
            for (platform, file, key, uri) in &builds {
                place.store.write(key, file)?;
                let tags = [
                    ("ver", version.to_string()),
                    ("os", platform.os().to_string()),
                    ("arch", platform.arch().to_string()),
                ];
                signed.push(Signed {
                    uri: uri.clone(),
                    envelope: signer
                        .sign_digest(Digest::from_reader(File::open(file)?).map_err(opki_error)?)
                        .map_err(opki_error)?,
                    tags: tags
                        .into_iter()
                        .map(|(tag, value)| (tag.to_string(), value))
                        .collect(),
                });
            }
            let withdrawn = runtime()?.block_on(async {
                let backend = Route53::from_env(None).await;
                publish_records(&backend, &publisher, name, &signed).await?;
                match keep {
                    // the newest that many stay, and this one whatever it is
                    Some(keep) => {
                        withdraw_records(&backend, &publisher, name, |place, other| {
                            place >= *keep && other != version
                        })
                        .await
                    }
                    None => Ok(Vec::new()),
                }
            })?;
            delete(&place, &withdrawn)?;
            let mut value = said(false);
            value["withdrawn"] = json!(withdrawn.iter().map(|(v, _)| v).collect::<Vec<_>>());
            out.say(value, |out| {
                let mut lines = vec![format!(
                    "{} {name} {version} for {}",
                    out.good("Published"),
                    builds
                        .iter()
                        .map(|(platform, ..)| platform.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                )];
                for (version, _) in &withdrawn {
                    lines.push(format!("{} {name} {version}", out.note("Withdrew")));
                }
                lines.join("\n")
            });
            Ok(())
        }
        cli::Bootstrap::List { publisher, name } => {
            let publisher: Domain = publisher.parse().map_err(opki_error)?;
            let found = runtime()?.block_on(async {
                let resolver = Resolver::builder().build().map_err(opki_error)?;
                resolver
                    .resolve_signed(&publisher, name)
                    .await
                    .map_err(opki_error)
            })?;
            let tag = |one: &Signed, tag: &str| one.tags.get(tag).cloned().unwrap_or_default();
            out.say(
                json!({"publisher": publisher.to_string(), "name": name, "programs": found.records.iter().map(|one| json!({
                    "version": tag(one, "ver"),
                    "platform": format!("{}-{}", tag(one, "os"), tag(one, "arch")),
                    "uri": one.uri,
                    "digest": one.envelope.digest.to_string(),
                })).collect::<Vec<_>>()}),
                |out| {
                    let rows = found
                        .records
                        .iter()
                        .map(|one| {
                            vec![
                                tag(one, "ver"),
                                format!("{}-{}", tag(one, "os"), tag(one, "arch")),
                                one.uri.clone(),
                            ]
                        })
                        .collect();
                    match found.records.is_empty() {
                        true => format!("No binaries named {name} are published by {publisher}"),
                        false => out.table(&["version", "platform", "uri"], rows),
                    }
                },
            );
            Ok(())
        }
        cli::Bootstrap::Remove {
            name,
            version,
            to,
            url,
            publisher,
        } => {
            let version = version.strip_prefix('v').unwrap_or(version);
            let publisher = publisher_of(publisher.as_deref())?;
            // where the programs are, to delete them too, if it is said
            let place = to
                .as_deref()
                .map(|to| Place::new(to, url.as_deref()))
                .transpose()?;
            let withdrawn = runtime()?.block_on(async {
                let backend = Route53::from_env(None).await;
                withdraw_records(&backend, &publisher, name, |_, other| other == version).await
            })?;
            if withdrawn.is_empty() {
                return Err(usage(format!(
                    "{publisher} has not published {name} {version}"
                )));
            }
            if let Some(place) = &place {
                delete(place, &withdrawn)?;
            }
            out.say(
                json!({"withdrawn": version, "name": name, "deleted": place.is_some()}),
                |out| match place.is_some() {
                    true => format!("{} {name} {version} and deleted its binaries", out.note("Withdrew")),
                    false => format!(
                        "{} {name} {version}; its binaries were not deleted because `--to` was not given",
                        out.note("Withdrew")
                    ),
                },
            );
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opki::{Algorithm, PrivateKey, dns::MemoryBackend};

    #[test]
    fn a_plain_version_is_three_numbers() {
        assert_eq!(plain("1.4.0"), Some([1, 4, 0]));
        assert_eq!(plain("v0.10.2"), Some([0, 10, 2]));
        for not in [
            "1.4",
            "1.4.0.1",
            "1.4.0-rc.1",
            "1.04.0",
            "1..0",
            "",
            "v",
            "a.b.c",
        ] {
            assert_eq!(plain(not), None, "{not}");
        }
    }

    #[test]
    fn a_program_says_what_it_is_for() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let elf = |machine: u16| {
            let mut head = vec![0x7f, b'E', b'L', b'F', 2, 1, 1, 0];
            head.resize(18, 0);
            head.extend(machine.to_le_bytes());
            head
        };
        let macho = |cpu: u32| {
            let mut head = vec![0xcf, 0xfa, 0xed, 0xfe];
            head.extend(cpu.to_le_bytes());
            head.resize(20, 0);
            head
        };
        let of = |path: &Path| platform_of(path).map(|platform| platform.to_string());
        assert_eq!(of(&file("a", &elf(62))).unwrap(), "linux-x8664");
        assert_eq!(of(&file("b", &elf(183))).unwrap(), "linux-arm64");
        assert_eq!(of(&file("c", &macho(0x0100_000c))).unwrap(), "darwin-arm64");
        // one for a Mac with an Intel processor is no platform there is
        assert!(of(&file("d", &macho(0x0100_0007))).is_err());
        // a script, a program for another processor, and one for more than one
        assert!(of(&file("e", b"#!/bin/sh\necho hello\n")).is_err());
        assert!(of(&file("f", &elf(3))).is_err());
        assert!(of(&file("g", &[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 2])).is_err());
        // and this program is for the machine the test runs on
        let this = std::env::current_exe().unwrap();
        assert_eq!(platform_of(&this).unwrap(), Platform::current().unwrap());
    }

    #[test]
    fn a_release_is_published_beside_the_others_and_old_ones_are_withdrawn() {
        let run = runtime().unwrap();
        let zone = MemoryBackend::new();
        let authority: Domain = "a.example".parse().unwrap();
        let signer = Signer::new(PrivateKey::generate(Algorithm::Ed25519).unwrap());
        let place = "https://hub.example/get/binaries";
        let release = |version: &str| -> Vec<Signed> {
            ["linux-arm64", "darwin-arm64"]
                .iter()
                .map(|platform| Signed {
                    uri: format!("{place}/{platform}/ops@{version}"),
                    envelope: signer
                        .sign(format!("{platform} {version}").as_bytes())
                        .unwrap(),
                    tags: [("ver", version)]
                        .into_iter()
                        .map(|(tag, value)| (tag.to_string(), value.to_string()))
                        .collect(),
                })
                .collect()
        };
        let listed = |zone: &MemoryBackend| -> Vec<String> {
            let signed = run.block_on(published(zone, &authority, "ops")).unwrap();
            versions(&signed)
                .into_iter()
                .map(|(version, _)| version)
                .collect()
        };

        for version in ["0.9.0", "0.10.0", "1.0.0"] {
            run.block_on(publish_records(&zone, &authority, "ops", &release(version)))
                .unwrap();
        }
        // the newest first, by their numbers and not as text
        assert_eq!(listed(&zone), ["1.0.0", "0.10.0", "0.9.0"]);

        // the newest two stay, and what is withdrawn says where its programs are
        let withdrawn = run
            .block_on(withdraw_records(&zone, &authority, "ops", |place, _| {
                place >= 2
            }))
            .unwrap();
        assert_eq!(withdrawn.len(), 1);
        assert_eq!(withdrawn[0].0, "0.9.0");
        assert_eq!(
            withdrawn[0].1,
            [
                format!("{place}/darwin-arm64/ops@0.9.0"),
                format!("{place}/linux-arm64/ops@0.9.0")
            ]
        );
        assert_eq!(listed(&zone), ["1.0.0", "0.10.0"]);
        // one version is withdrawn by what it is
        run.block_on(withdraw_records(&zone, &authority, "ops", |_, version| {
            version == "1.0.0"
        }))
        .unwrap();
        assert_eq!(listed(&zone), ["0.10.0"]);
        // and with nothing to withdraw, nothing is changed
        assert!(
            run.block_on(withdraw_records(&zone, &authority, "ops", |place, _| place >= 5))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn where_a_program_is_fetched_from_follows_from_where_it_is_put() {
        let dir = tempfile::tempdir().unwrap();
        let to = format!("file://{}", dir.path().display());
        let place = Place::new(&to, Some("https://hub.example/get/binaries/")).unwrap();
        let key = Place::key("linux-arm64".parse().unwrap(), "ops", "1.4.0").unwrap();
        assert_eq!(key, "linux-arm64/ops@1.4.0");
        let uri = place.uri(&key);
        assert_eq!(
            uri,
            "https://hub.example/get/binaries/linux-arm64/ops@1.4.0"
        );
        assert_eq!(place.key_of(&uri), Some(key));
        // what is fetched from somewhere else is not this place's to delete
        assert_eq!(
            place.key_of("https://other.example/get/binaries/linux-arm64/ops@1.4.0"),
            None
        );
        assert!(Place::new("https://hub.example/get", None).is_err());
    }
}
