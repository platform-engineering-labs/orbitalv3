//! A package of a tree of the old orbital, as this orbital records one: its
//! manifest as this orbital writes it, whether it was asked for, and whether
//! it is frozen.
//!
//! A manifest of the old orbital has the fields this one has, written a
//! little differently, and three things that do not carry over:
//!
//! - **A file's digest** was SHA-256, and here it is SHA-512. So each file is
//!   read where it is in the tree, and what is recorded is the digest and the
//!   size of what is there: the state says what the tree has. A file that is
//!   not there is not recorded.
//! - **The signature** was of the old shape, which this orbital cannot
//!   verify. An adopted package has none: it was verified by the old orbital
//!   when it was installed, and is verified by this one when it is updated.
//! - **Whether a package was asked for** was not kept, and cannot be worked
//!   out: a plugin depends on the program it is for, which is the one that
//!   was asked for. So every package is recorded as asked for, and none is
//!   taken out for not being needed.

use super::bolt::Result;
use super::state::Kept;
use orbital::{
    Action, Dir, File, Header, Manifest, Method, Name, Operator, PackageName, Requirement, SymLink,
    Version,
    opki::{Digest, Domain},
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// The build time the old orbital wrote where a version had none: Go's zero
/// time.
const NO_BUILD_TIME: &str = "_00010101T000000Z";

/// A package to record as installed, and as asked for: every one is.
#[derive(Debug)]
pub struct Adopted {
    pub manifest: Manifest,
    pub frozen: bool,
}

/// What adopting a tree gives: its packages in the order of their names,
/// and what was found on the way that the user is told.
#[derive(Debug, Default)]
pub struct Adoption {
    pub packages: Vec<Adopted>,
    pub notes: Vec<String>,
}

#[derive(Deserialize)]
struct Old {
    name: String,
    version: String,
    publisher: String,
    #[serde(default)]
    originator: Option<String>,
    #[serde(default)]
    license: Option<String>,
    arch: String,
    os: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    requirements: Option<Vec<OldRequirement>>,
    #[serde(default)]
    metadata: Option<BTreeMap<String, BTreeMap<String, String>>>,
    #[serde(default)]
    actions: Vec<OldAction>,
}

#[derive(Deserialize)]
struct OldRequirement {
    name: String,
    method: String,
    #[serde(default)]
    operator: Option<String>,
    #[serde(default)]
    version: Option<String>,
}

/// An action of any type: each has the fields of its own.
#[derive(Deserialize)]
struct OldAction {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    owner: String,
    #[serde(default)]
    group: String,
    #[serde(default)]
    mode: String,
    #[serde(default)]
    target: String,
    #[serde(default)]
    offset: u64,
    #[serde(default)]
    csize: u64,
    #[serde(default)]
    size: u64,
}

fn said<T, E: std::fmt::Display>(result: std::result::Result<T, E>) -> Result<T> {
    result.map_err(|error| error.to_string())
}

/// Text of a header as this orbital takes it: nothing where there is none,
/// with no control character, and no longer than it may be. What the old
/// orbital took and this one does not is put right and not refused.
fn text(old: &str, most: usize, lines: bool) -> String {
    old.chars()
        .filter(|c| !c.is_control() || (lines && matches!(c, '\n' | '\t')))
        .take(most)
        .collect::<String>()
        .trim()
        .to_string()
}

/// A requirement as this orbital has one. A name without a publisher is a
/// package of the same publisher.
fn requirement(old: &OldRequirement, publisher: &Domain) -> Result<Requirement> {
    let name = match old.name.contains('/') {
        true => said(old.name.parse::<PackageName>())?,
        false => PackageName::new(publisher.clone(), said(old.name.parse::<Name>())?),
    };
    let method: Method = said(old.method.parse())?;
    let operator: Operator = match &old.operator {
        Some(operator) if !operator.is_empty() => said(operator.parse())?,
        _ => Operator::Any,
    };
    match (&old.version, operator) {
        (_, Operator::Any) | (None, _) => Ok(Requirement::any(name, method)),
        (Some(version), operator) => {
            // one with no build time, which the old orbital wrote as a time
            let version = version.strip_suffix(NO_BUILD_TIME).unwrap_or(version);
            said(Requirement::new(
                name,
                method,
                operator,
                said(version.parse::<Version>())?,
            ))
        }
    }
}

/// One package, as this orbital records it. `root` is the tree, where its
/// files are read.
fn package(manifest: &[u8], root: &Path, notes: &mut Vec<String>) -> Result<Manifest> {
    let old: Old = said(serde_json::from_slice(manifest))?;
    let publisher: Domain = said(old.publisher.parse())?;
    let name: Name = said(old.name.parse())?;
    let whole = PackageName::new(publisher.clone(), name.clone());

    let mut requirements = Vec::new();
    for one in old.requirements.iter().flatten() {
        match requirement(one, &publisher) {
            Ok(requirement) => requirements.push(requirement),
            Err(why) => notes.push(format!(
                "{whole}: its requirement on {} is left out: {why}",
                one.name
            )),
        }
    }
    let optional = |old: &Option<String>| {
        old.as_deref()
            .map(|old| text(old, 255, false))
            .filter(|text| !text.is_empty())
    };
    let header = Header {
        name,
        version: said(old.version.parse())?,
        publisher,
        originator: optional(&old.originator),
        license: optional(&old.license),
        arch: said(old.arch.parse())?,
        os: said(old.os.parse())?,
        summary: text(&old.summary, 255, false),
        description: text(&old.description, 65535, true),
        requirements,
        metadata: old.metadata.unwrap_or_default(),
    };

    let mut actions = Vec::new();
    for action in &old.actions {
        match action.kind.as_str() {
            // of the old shape, which is not verified here
            "Signature" => {}
            "Dir" => actions.push(Action::Dir(Dir {
                path: said(action.path.parse())?,
                owner: said(action.owner.parse())?,
                group: said(action.group.parse())?,
                mode: said(action.mode.parse())?,
            })),
            "SymLink" => actions.push(Action::SymLink(SymLink {
                path: said(action.path.parse())?,
                owner: said(action.owner.parse())?,
                group: said(action.group.parse())?,
                target: said(action.target.parse())?,
            })),
            "File" => {
                let path: orbital::TreePath = said(action.path.parse())?;
                // what is there, and not what a link at the path leads to
                let at = root.join(path.as_str());
                let found = std::fs::symlink_metadata(&at)
                    .ok()
                    .filter(|found| found.is_file());
                let Some(found) = found else {
                    notes.push(format!(
                        "{whole}: {path} is not in the tree, and is not recorded"
                    ));
                    continue;
                };
                let file = std::fs::File::open(&at).map_err(|error| format!("{path}: {error}"))?;
                let digest = Digest::from_reader(std::io::BufReader::new(file))
                    .map_err(|error| format!("{path}: {error}"))?;
                if found.len() != action.size {
                    notes.push(format!(
                        "{whole}: {path} was changed since it was installed, and is recorded as it is"
                    ));
                }
                actions.push(Action::File(File {
                    path,
                    owner: said(action.owner.parse())?,
                    group: said(action.group.parse())?,
                    mode: said(action.mode.parse())?,
                    digest,
                    // where it was in the archive it came from
                    offset: action.offset,
                    csize: action.csize,
                    size: found.len(),
                }));
            }
            other => return Err(format!("it has an action of the type {other}")),
        }
    }
    said(Manifest::new(header, actions))
}

/// Every package a tree of the old orbital has, as this orbital records
/// them. `root` is the tree.
///
/// A package that cannot be made one this orbital takes is an error that
/// names it, and nothing is adopted: a tree is adopted whole.
pub fn adopt(kept: &Kept, root: &Path) -> Result<Adoption> {
    let mut adoption = Adoption::default();
    let mut manifests = Vec::new();
    for old in &kept.packages {
        let manifest = package(&old.manifest, root, &mut adoption.notes)
            .map_err(|why| format!("the package {} cannot be adopted: {why}", old.name))?;
        manifests.push(manifest);
    }
    manifests.sort_by_key(|manifest| manifest.header().package_name());

    // frozen, as the old orbital said it: by a package's name and version
    let mut frozen: BTreeSet<&str> = kept.frozen.iter().map(String::as_str).collect();
    for manifest in manifests {
        let header = manifest.header();
        let frozen = frozen.remove(format!("{}@{}", header.name.as_str(), header.version).as_str());
        adoption.packages.push(Adopted { manifest, frozen });
    }
    for id in frozen {
        adoption.notes.push(format!(
            "{id} was frozen and is not installed: nothing is frozen for it"
        ));
    }
    Ok(adoption)
}

#[cfg(test)]
mod tests {
    use super::super::state::Package;
    use super::*;

    fn kept(name: &str) -> Kept {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/v2")
            .join(name);
        Kept::read(&path).unwrap()
    }

    /// A state of one package, whose manifest is `manifest`.
    fn one(manifest: serde_json::Value) -> Kept {
        Kept {
            packages: vec![Package {
                name: manifest["name"].as_str().unwrap_or("none").to_string(),
                manifest: manifest.to_string().into_bytes(),
            }],
            frozen: Vec::new(),
        }
    }

    fn old(name: &str) -> serde_json::Value {
        serde_json::json!({
            "name": name, "version": "1.0.0_20260101T000000Z", "publisher": "a.example",
            "arch": "arm64", "os": "darwin", "summary": "a package", "description": "",
            "requirements": null, "metadata": null, "Priority": 0, "Location": 0,
            "actions": [],
        })
    }

    #[test]
    fn a_tree_of_the_old_orbital_is_adopted() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("bin")).unwrap();
        // one file as it was installed, and one that was changed since
        std::fs::write(root.path().join("bin/app"), "a".repeat(34)).unwrap();
        std::fs::write(root.path().join("bin/lib"), "changed").unwrap();

        let adoption = adopt(&kept("state-4096.db"), root.path()).unwrap();
        assert_eq!(adoption.packages.len(), 28);
        let of = |name: &str| {
            adoption
                .packages
                .iter()
                .find(|one| one.manifest.header().name.as_str() == name)
                .unwrap()
        };

        // the header, as this orbital has one
        let app = of("app");
        let header = app.manifest.header();
        assert_eq!(header.package_name().to_string(), "a.example/app");
        assert_eq!(header.version.to_string(), "1.2.3_20260716T225337Z");
        assert_eq!(header.platform().to_string(), "linux-arm64");
        assert_eq!(header.license.as_deref(), Some("Apache 2.0"));
        assert_eq!(header.originator, None);
        assert_eq!(header.metadata["display"]["kind"], "plugin");
        let requirements: Vec<String> = header
            .requirements
            .iter()
            .map(|one| {
                format!(
                    "{} {} {}",
                    one.name(),
                    one.operator().as_str(),
                    one.version().map(ToString::to_string).unwrap_or_default()
                )
            })
            .collect();
        assert_eq!(
            requirements,
            ["a.example/lib GTE 1.0.0", "a.example/tool ANY "]
        );

        // its contents: the file as it is in the tree, and no signature
        assert_eq!(app.manifest.signatures().count(), 0);
        let Some(Action::File(file)) = app.manifest.at(&"bin/app".parse().unwrap()) else {
            panic!("bin/app is not recorded")
        };
        assert_eq!(file.digest, Digest::of("a".repeat(34).as_bytes()));
        assert_eq!((file.size, file.mode.to_string()), (34, "0755".to_string()));
        assert_eq!(file.group.to_string(), "admin");
        assert!(matches!(
            app.manifest.at(&"bin/app-link".parse().unwrap()),
            Some(Action::SymLink(link)) if link.target.to_string() == "app"
        ));

        // one that was changed is recorded as it is, and one that is not
        // there is not recorded: both are said
        let lib = of("lib");
        let Some(Action::File(file)) = lib.manifest.at(&"bin/lib".parse().unwrap()) else {
            panic!("bin/lib is not recorded")
        };
        assert_eq!((file.size, &file.digest), (7, &Digest::of(b"changed")));
        assert!(
            lib.manifest
                .at(&"share/lib/file-0000".parse().unwrap())
                .is_none()
        );
        assert!(lib.manifest.at(&"share/lib".parse().unwrap()).is_some());
        let noted = |text: &str| adoption.notes.iter().any(|note| note == text);
        assert!(noted(
            "a.example/lib: bin/lib was changed since it was installed, and is recorded as it is"
        ));
        assert!(noted(
            "a.example/lib: share/lib/file-0000 is not in the tree, and is not recorded"
        ));

        // what was frozen is
        assert!(lib.frozen && of("tool").frozen);
        assert!(!app.frozen);
    }

    #[test]
    fn what_the_old_orbital_wrote_its_own_way_is_read() {
        let root = tempfile::tempdir().unwrap();
        let mut manifest = old("app");
        manifest["originator"] = "".into();
        manifest["license"] = "MIT\u{7}".into();
        manifest["summary"] = "two\nlines".into();
        manifest["requirements"] = serde_json::json!([
            // a version with no build time, as the old orbital wrote one
            {"name": "base", "method": "depends", "operator": "GTE", "version": "0.89.0_00010101T000000Z"},
            {"name": "b.example/other", "method": "conflicts", "operator": "ANY", "version": null},
            // and one this orbital does not take
            {"name": "Not A Name", "method": "depends", "operator": "ANY", "version": null},
        ]);
        let adoption = adopt(&one(manifest), root.path()).unwrap();
        let header = adoption.packages[0].manifest.header();
        assert_eq!(header.originator, None);
        assert_eq!(header.license.as_deref(), Some("MIT"));
        assert_eq!(header.summary, "twolines");
        assert!(header.metadata.is_empty());
        let requirements: Vec<String> = header
            .requirements
            .iter()
            .map(|one| {
                format!(
                    "{} {} {}",
                    one.method().as_str(),
                    one.name(),
                    one.version().map(ToString::to_string).unwrap_or_default()
                )
            })
            .collect();
        assert_eq!(
            requirements,
            [
                "depends a.example/base 0.89.0",
                "conflicts b.example/other "
            ]
        );
        assert_eq!(adoption.notes.len(), 1);
        assert!(
            adoption.notes[0]
                .starts_with("a.example/app: its requirement on Not A Name is left out"),
            "{}",
            adoption.notes[0]
        );
    }

    #[test]
    fn a_package_that_is_none_stops_the_adoption_and_is_named() {
        let root = tempfile::tempdir().unwrap();
        let mut manifest = old("app");
        manifest["version"] = "not a version".into();
        let why = adopt(&one(manifest), root.path()).unwrap_err();
        assert!(
            why.starts_with("the package app cannot be adopted: "),
            "{why}"
        );

        let mut manifest = old("app");
        manifest["actions"] = serde_json::json!([{"type": "Hook", "path": "x"}]);
        let why = adopt(&one(manifest), root.path()).unwrap_err();
        assert!(why.ends_with("it has an action of the type Hook"), "{why}");

        // and what was frozen and is not there is said
        let mut state = one(old("app"));
        state.frozen = vec!["gone@1.0.0_20260101T000000Z".to_string()];
        let adoption = adopt(&state, root.path()).unwrap();
        assert!(!adoption.packages[0].frozen);
        assert_eq!(adoption.notes.len(), 1);
    }

    /// A real tree, said to see it: the one `OPS_V2_TREE` names.
    #[test]
    #[ignore = "reads the tree OPS_V2_TREE names"]
    fn a_real_tree_is_adopted() {
        let root = std::path::PathBuf::from(std::env::var("OPS_V2_TREE").unwrap());
        let state = Kept::read(&root.join(".ops/state.db")).unwrap();
        let adoption = adopt(&state, &root).unwrap();
        for one in &adoption.packages {
            let header = one.manifest.header();
            println!(
                "{} {} frozen={} contents={} requirements={}",
                header.package_name(),
                header.version,
                one.frozen,
                one.manifest.contents().count(),
                header.requirements.len()
            );
        }
        println!("{} notes", adoption.notes.len());
        for note in adoption.notes.iter().take(20) {
            println!("  {note}");
        }
    }
}
