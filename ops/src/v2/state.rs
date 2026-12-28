//! What the old orbital kept of a tree in its `state.db`: a bbolt file,
//! written with storm.
//!
//! storm keeps the records of each type in a bucket named for the type. A
//! record's key is its id, as it is, and its value is the record as JSON.
//! The buckets storm keeps beside the records, for its indexes and for what
//! it has to know of itself, are buckets within that one, so the records
//! are the keys that have a value.
//!
//! Of what the old orbital kept, two things are read: the packages that are
//! installed, each with its manifest, and which of them are frozen. Which
//! package has which path is in the manifests, and the transactions are not
//! kept.

use super::bolt::{Bolt, Entry, Result};
use base64::Engine;
use serde::Deserialize;
use std::path::Path;

/// The bucket of the installed packages, and of what is frozen.
const PACKAGES: &[u8] = b"PkgEntry";
const FROZEN: &[u8] = b"FrozenEntry";

/// What a tree of the old orbital has installed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// Each installed package, in the order of the names.
    pub packages: Vec<Package>,
    /// The ids of the packages that are frozen, as the old orbital wrote
    /// them: `name@version`.
    pub frozen: Vec<String>,
}

/// An installed package, as it was kept.
#[derive(Debug, PartialEq, Eq)]
pub struct Package {
    /// Its name, without its publisher.
    pub name: String,
    /// Its manifest, as the JSON the old orbital wrote.
    pub manifest: Vec<u8>,
}

#[derive(Deserialize)]
struct PkgEntry {
    #[serde(rename = "Name")]
    name: String,
    /// Bytes, which Go writes in JSON as base64.
    #[serde(rename = "Manifest")]
    manifest: String,
}

#[derive(Deserialize)]
struct FrozenEntry {
    #[serde(rename = "PkgId")]
    id: String,
}

/// The records of a type: the values of its bucket, each read as JSON. A
/// file that has no bucket for the type has no records of it.
fn records<T: for<'de> Deserialize<'de>>(file: &Bolt, of: &[u8]) -> Result<Vec<T>> {
    let Some(bucket) = file.root().bucket(of)? else {
        return Ok(Vec::new());
    };
    let name = String::from_utf8_lossy(of);
    bucket
        .entries()?
        .into_iter()
        .filter_map(|(key, entry)| match entry {
            Entry::Value(value) => Some((key, value)),
            // what storm keeps for itself
            Entry::Bucket(_) => None,
        })
        .map(|(key, value)| {
            serde_json::from_slice(value).map_err(|error| {
                format!(
                    "the {name} record {} cannot be read: {error}",
                    String::from_utf8_lossy(key)
                )
            })
        })
        .collect()
}

impl Kept {
    /// Read the state at `path`.
    pub fn read(path: &Path) -> Result<Kept> {
        let file = Bolt::open(path)?;
        Kept::of(&file).map_err(|why| format!("{}: {why}", path.display()))
    }

    /// What a file that was read already has.
    pub fn of(file: &Bolt) -> Result<Kept> {
        let mut packages = Vec::new();
        for entry in records::<PkgEntry>(file, PACKAGES)? {
            let manifest = base64::engine::general_purpose::STANDARD
                .decode(&entry.manifest)
                .map_err(|error| {
                    format!("the manifest of {} cannot be read: {error}", entry.name)
                })?;
            packages.push(Package {
                name: entry.name,
                manifest,
            });
        }
        packages.sort_by(|a, b| a.name.cmp(&b.name));
        let mut frozen: Vec<String> = records::<FrozenEntry>(file, FROZEN)?
            .into_iter()
            .map(|entry| entry.id)
            .collect();
        frozen.sort();
        Ok(Kept { packages, frozen })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A state the tests keep: written by `tests/v2/gen`, with the old
    /// orbital's storm and bbolt.
    fn kept(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/v2")
            .join(name)
    }

    #[test]
    fn what_was_installed_and_frozen_is_read() {
        // of either size of page, which the machine that wrote it chose
        let small = Kept::read(&kept("state-4096.db")).unwrap();
        let large = Kept::read(&kept("state-16384.db")).unwrap();
        assert_eq!(small, large);

        let names: Vec<&str> = small.packages.iter().map(|one| one.name.as_str()).collect();
        assert_eq!(names.len(), 28);
        assert_eq!(&names[..3], ["app", "big", "extra-00"]);
        assert_eq!(&names[26..], ["lib", "tool"]);
        assert_eq!(
            small.frozen,
            [
                "lib@1.0.0_20260101T000000Z",
                "tool@2.0.0-rc.1_20260301T120000Z"
            ]
        );

        // a manifest is the JSON that was written, whole
        let app: serde_json::Value = serde_json::from_slice(&small.packages[0].manifest).unwrap();
        assert_eq!(app["name"], "app");
        assert_eq!(app["version"], "1.2.3_20260716T225337Z");
        assert_eq!(app["publisher"], "a.example");
        assert_eq!(app["requirements"][0]["name"], "lib");
        assert_eq!(app["metadata"]["display"]["kind"], "plugin");
        assert_eq!(app["actions"][2]["path"], "bin/app");
        // and one that is longer than a page, which runs over several
        let big = &small.packages[1];
        assert!(big.manifest.len() > 16384 * 2, "{}", big.manifest.len());
        let big: serde_json::Value = serde_json::from_slice(&big.manifest).unwrap();
        assert_eq!(big["actions"].as_array().unwrap().len(), 406);
        assert_eq!(big["actions"][405]["path"], "share/big/file-0399");
    }

    #[test]
    fn a_state_with_nothing_in_it_has_nothing() {
        assert_eq!(
            Kept::read(&kept("state-empty.db")).unwrap(),
            Kept::default()
        );
    }

    #[test]
    fn what_is_no_state_is_an_error_and_never_a_panic() {
        // no file, and a file that is something else
        assert!(Kept::read(&kept("none.db")).is_err());
        assert!(Bolt::of(Vec::new()).is_err());
        assert!(Bolt::of(b"SQLite format 3\0".repeat(4096)).is_err());

        // a state that was cut short, or has a byte that is wrong: it is
        // read as it can be, or refused, and neither goes past its end
        let whole = std::fs::read(kept("state-4096.db")).unwrap();
        for length in [
            0,
            15,
            16,
            80,
            4095,
            4096,
            8192,
            12288,
            20000,
            whole.len() - 1,
        ] {
            if let Ok(file) = Bolt::of(whole[..length].to_vec()) {
                let _ = Kept::of(&file);
            }
        }
        // bytes all through the pages that are used, one at a time, in a few
        // ways: a step that is no divisor of an element's size, so that every
        // field of a page is reached somewhere
        let used = whole.len().min(4096 * 40);
        for at in (0..used).step_by(251) {
            for change in [0xff, 0x01, 0x80] {
                let mut wrong = whole.clone();
                wrong[at] ^= change;
                if let Ok(file) = Bolt::of(wrong) {
                    let _ = Kept::of(&file);
                }
            }
        }
    }

    /// A real state, said to see it: the file `OPS_V2_STATE` names.
    #[test]
    #[ignore = "reads the file OPS_V2_STATE names"]
    fn a_real_state_is_shown() {
        let path = std::env::var("OPS_V2_STATE").unwrap();
        let kept = Kept::read(Path::new(&path)).unwrap();
        for package in &kept.packages {
            let manifest: serde_json::Value = serde_json::from_slice(&package.manifest).unwrap();
            println!(
                "{} {} {} bytes, {} actions",
                package.name,
                manifest["version"],
                package.manifest.len(),
                manifest["actions"].as_array().map_or(0, Vec::len)
            );
        }
        println!("frozen: {:?}", kept.frozen);
        if let Ok(shown) = std::env::var("OPS_V2_SHOW") {
            let package = kept.packages.iter().find(|one| one.name == shown).unwrap();
            println!("{}", String::from_utf8_lossy(&package.manifest));
        }
    }
}
