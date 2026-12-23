//! Changing a tree's packages, a transaction at a time, against the rules
//! in `Design.md`.
//!
//! The cases are the cross-implementation test vectors. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(all(feature = "tree", unix))]

mod common;

use orbital::{
    File, Id, Manifest, Platform,
    solve::Policy,
    tree::{Contents, Operation, Packages, Tree, TreeConfig},
};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Write,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

const BUILT: &str = "20261221T093000Z";
/// The digest of nothing: the manifests of these cases say every file is
/// empty, and what a file holds is given beside the manifest.
const DIGEST: &str = "sha512:cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e";
const FIRST: &str = "3NnzQ7g1lKPBDW6SDpUWZGSOIGd";
const SECOND: &str = "3NnzQ7hukquUC5KuGBoKjcxB2D9";
const THIRD: &str = "3NnzQ7jnkquUC5KuGBoKjcxB2D9";
const FOURTH: &str = "3NnzQ7kzkquUC5KuGBoKjcxB2D9";
const FIFTH: &str = "3NnzQ7mzkquUC5KuGBoKjcxB2D9";

/// A package that can be installed: its manifest, and the text of each of
/// its files, by path.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Package {
    manifest: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    contents: BTreeMap<String, String>,
}

/// One thing that is done, to a tree that was just made.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    /// - `put`: what is in `things` is made in the tree, as somebody other
    ///   than a package would: `d:<path>` a directory and `f:<path>=<text>`
    ///   a file.
    /// - `begin`: the transaction `by` begins, with `operations`, each
    ///   `install <id>`, `install <id> asked` or `remove <id>`, and with
    ///   `packages` to install from.
    /// - `resume`: the transaction `by` is done, or taken up again, with
    ///   `packages` to install from. With `fail`, the contents of the file
    ///   at that path cannot be had.
    /// - `abandon`: the transaction `by` is closed as it stands.
    /// - `reverse`: the transaction `by` begins, which reverses the
    ///   transaction `of`, with `packages` to install from.
    /// - `freeze`: the packages named in `things` are frozen.
    op: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    things: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    operations: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    packages: Vec<Package>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    of: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// `ok` for each step, or the code of its error.
    steps: Vec<String>,
    /// What is in the tree at the end apart from its own directory, in the
    /// order of the paths: `dir <mode> <path>`, `file <mode> <path> <text>`
    /// and `symlink <path> -> <target>`.
    tree: Vec<String>,
    /// What is installed, in order: the id, then ` asked` if it was asked
    /// for, and ` by <transaction>`.
    installed: Vec<String>,
    /// The transactions, oldest first: the id and how it stands, with
    /// ` reversing <id>` after one that reverses another, and then
    /// each operation as it was given, with ` done` after one that is done.
    transactions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    steps: Vec<Step>,
    expect: Outcome,
}

/// The packages of a step, which cannot give the file at `fail`.
struct Given<'a> {
    packages: &'a [Package],
    fail: Option<&'a str>,
}

struct Texts<'a> {
    texts: &'a BTreeMap<String, String>,
    fail: Option<&'a str>,
}

impl Contents for Texts<'_> {
    fn write(&mut self, file: &File, out: &mut dyn Write) -> orbital::Result<()> {
        if self.fail == Some(file.path.as_str()) {
            return Err(std::io::Error::other("the contents cannot be had").into());
        }
        let text = self
            .texts
            .get(file.path.as_str())
            .map_or("", String::as_str);
        out.write_all(text.as_bytes())?;
        Ok(())
    }
}

impl Packages for Given<'_> {
    fn package(&mut self, id: &Id) -> orbital::Result<(Manifest, Box<dyn Contents + '_>)> {
        for package in self.packages {
            let manifest = Manifest::from_json(package.manifest.as_bytes())?;
            if manifest.header().id()? == *id {
                let texts = Texts {
                    texts: &package.contents,
                    fail: self.fail,
                };
                return Ok((manifest, Box::new(texts)));
            }
        }
        Err(orbital::Error::NoSuchPackage(id.to_string()))
    }
}

fn chmod(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

impl Step {
    fn run(&self, tree: &mut Tree) -> orbital::Result<()> {
        let mut given = Given {
            packages: &self.packages,
            fail: self.fail.as_deref(),
        };
        let by = || self.by.as_deref().unwrap().parse();
        match self.op.as_str() {
            "put" => {
                for thing in &self.things {
                    let (kind, rest) = thing.split_once(':').unwrap();
                    let (path, text) = rest.split_once('=').unwrap_or((rest, ""));
                    let place = tree.root().join(path);
                    let mut above = tree.root().to_path_buf();
                    for part in Path::new(path).parent().unwrap().components() {
                        above.push(part);
                        if !above.exists() {
                            std::fs::create_dir(&above).unwrap();
                            chmod(&above, 0o755);
                        }
                    }
                    if kind == "d" {
                        std::fs::create_dir(&place).unwrap();
                        chmod(&place, 0o755);
                    } else {
                        std::fs::write(&place, text).unwrap();
                        chmod(&place, 0o644);
                    }
                }
            }
            "begin" => {
                let mut operations = Vec::new();
                for text in &self.operations {
                    let mut words = text.split(' ');
                    let (change, package) = (words.next().unwrap(), words.next().unwrap());
                    operations.push(match change {
                        "install" => {
                            Operation::install(package.parse()?, words.next() == Some("asked"))
                        }
                        _ => Operation::remove(package.parse()?),
                    });
                }
                tree.begin(&by()?, &[], Policy::Updated, None, &operations, &mut given)?;
            }
            "resume" => tree.resume(&by()?, &mut given)?,
            "abandon" => tree.abandon(&by()?)?,
            "reverse" => {
                let of = self.of.as_deref().unwrap().parse()?;
                tree.reverse(&by()?, &of, &mut given)?;
            }
            "freeze" => {
                let mut state = tree.state()?;
                for name in &self.things {
                    state.set_frozen(&name.parse()?, true)?;
                }
            }
            other => panic!("unknown step {other}"),
        }
        Ok(())
    }
}

fn listing(root: &Path, dir: &Path, lines: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let place = entry.unwrap().path();
        let path = place
            .strip_prefix(root)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        if path == ".ops" {
            continue;
        }
        let found = std::fs::symlink_metadata(&place).unwrap();
        let mode = found.mode() & 0o7777;
        let line = if found.file_type().is_symlink() {
            let target = std::fs::read_link(&place).unwrap();
            format!("symlink {path} -> {}", target.display())
        } else if found.is_dir() {
            listing(root, &place, lines);
            format!("dir {mode:04o} {path}")
        } else {
            let text = std::fs::read_to_string(&place).unwrap();
            format!("file {mode:04o} {path} {text}")
        };
        lines.push((path, line));
    }
}

impl Case {
    fn run(&self) -> Outcome {
        let dir = tempfile::tempdir().unwrap();
        let config = TreeConfig::new("linux-arm64".parse::<Platform>().unwrap()).unwrap();
        let mut tree = Tree::init(&dir.path().join("tree"), &config).unwrap();
        let steps = self
            .steps
            .iter()
            .map(|step| match step.run(&mut tree) {
                Ok(()) => "ok".to_string(),
                Err(error) => pelz::Code::code(&error).to_string(),
            })
            .collect();
        let mut lines = Vec::new();
        listing(tree.root(), tree.root(), &mut lines);
        lines.sort();
        let state = tree.state().unwrap();
        let installed = state
            .installed()
            .unwrap()
            .iter()
            .map(|package| {
                let record = state
                    .get(&package.header().package_name())
                    .unwrap()
                    .unwrap();
                format!(
                    "{}{} by {}",
                    package.id(),
                    if package.requested { " asked" } else { "" },
                    record.installed_by
                )
            })
            .collect();
        let transactions = state
            .transactions()
            .unwrap()
            .iter()
            .map(|(id, status)| {
                let transaction = state.transaction(id).unwrap().unwrap();
                let mut line = format!("{id} {}", status.as_str());
                if let Some(reversed) = &transaction.reverses {
                    line.push_str(&format!(" reversing {reversed}"));
                }
                for operation in &transaction.operations {
                    line.push_str(&format!(
                        "; {} {}{}{}",
                        operation.change.as_str(),
                        operation.package,
                        if operation.requested { " asked" } else { "" },
                        if operation.done { " done" } else { "" }
                    ));
                }
                line
            })
            .collect();
        Outcome {
            steps,
            tree: lines.into_iter().map(|(_, line)| line).collect(),
            installed,
            transactions,
        }
    }
}

// --- writing a case ---

fn id(short: &str) -> String {
    let (name, version) = short.split_once('@').unwrap();
    format!("a.example/{name}@{version}_{BUILT}")
}

/// A package, from contents written short: `d:<path>`, `f:<path>=<text>` and
/// `l:<path>><target>`, with `@<mode>` after a path whose mode is not 0755
/// for a directory or 0644 for a file.
fn package(short: &str, contents: &[&str]) -> Package {
    needing(short, contents, &[])
}

/// A package that needs the packages `needs`, in any version.
fn needing(short: &str, contents: &[&str], needs: &[&str]) -> Package {
    let (name, version) = short.split_once('@').unwrap();
    let needs: Vec<String> = needs
        .iter()
        .map(|name| format!(r#"{{"name":"a.example/{name}","method":"depends","operator":"ANY"}}"#))
        .collect();
    let header = format!(
        r#""v":1,"name":"{name}","version":"{version}_{BUILT}","publisher":"a.example","arch":"arm64","os":"linux","summary":"","description":"","requirements":[{}],"metadata":{{}}"#,
        needs.join(",")
    );
    let mut texts = BTreeMap::new();
    let mut actions = Vec::new();
    for short in contents {
        let (kind, rest) = short.split_once(':').unwrap();
        let (rest, more) = match kind {
            "f" => rest.split_once('=').unwrap_or((rest, "")),
            "l" => rest.split_once('>').unwrap(),
            _ => (rest, ""),
        };
        let (path, mode) = match rest.split_once('@') {
            Some((path, mode)) => (path, mode),
            None if kind == "d" => (rest, "0755"),
            None => (rest, "0644"),
        };
        let place = format!(r#""path":"{path}","owner":"root","group":"root""#);
        actions.push((
            path.to_string(),
            match kind {
                "d" => format!(r#"{{"type":"Dir",{place},"mode":"{mode}"}}"#),
                "f" => {
                    texts.insert(path.to_string(), more.to_string());
                    format!(
                        r#"{{"type":"File",{place},"mode":"{mode}","digest":"{DIGEST}","offset":0,"csize":0,"size":0}}"#
                    )
                }
                _ => format!(r#"{{"type":"SymLink",{place},"target":"{more}"}}"#),
            },
        ));
    }
    actions.sort();
    let actions: Vec<String> = actions.into_iter().map(|(_, action)| action).collect();
    let text = format!(r#"{{{header},"actions":[{}]}}"#, actions.join(","));
    Package {
        manifest: Manifest::from_json(text.as_bytes()).unwrap().to_json(),
        contents: texts,
    }
}

fn put(things: &[&str]) -> Step {
    Step {
        op: "put".to_string(),
        things: things.iter().map(ToString::to_string).collect(),
        ..Step::default()
    }
}

fn begin(by: &str, operations: &[String], packages: &[&Package]) -> Step {
    Step {
        op: "begin".to_string(),
        by: Some(by.to_string()),
        operations: operations.to_vec(),
        packages: packages.iter().map(|package| (*package).clone()).collect(),
        ..Step::default()
    }
}

fn resume(by: &str, packages: &[&Package]) -> Step {
    Step {
        op: "resume".to_string(),
        by: Some(by.to_string()),
        packages: packages.iter().map(|package| (*package).clone()).collect(),
        ..Step::default()
    }
}

fn failing(mut step: Step, path: &str) -> Step {
    step.fail = Some(path.to_string());
    step
}

fn abandon(by: &str) -> Step {
    Step {
        op: "abandon".to_string(),
        by: Some(by.to_string()),
        ..Step::default()
    }
}

fn reverse(by: &str, of: &str, packages: &[&Package]) -> Step {
    Step {
        op: "reverse".to_string(),
        by: Some(by.to_string()),
        of: Some(of.to_string()),
        packages: packages.iter().map(|package| (*package).clone()).collect(),
        ..Step::default()
    }
}

fn freeze(names: &[&str]) -> Step {
    Step {
        op: "freeze".to_string(),
        things: names
            .iter()
            .map(|name| format!("a.example/{name}"))
            .collect(),
        ..Step::default()
    }
}

fn install(short: &str) -> String {
    format!("install {}", id(short))
}

fn remove(short: &str) -> String {
    format!("remove {}", id(short))
}

fn case(
    name: &str,
    steps: Vec<Step>,
    gave: &[&str],
    tree: &[&str],
    installed: &[String],
    transactions: &[String],
) -> Case {
    Case {
        name: name.to_string(),
        steps,
        expect: Outcome {
            steps: gave.iter().map(ToString::to_string).collect(),
            tree: tree.iter().map(ToString::to_string).collect(),
            installed: installed.to_vec(),
            transactions: transactions.to_vec(),
        },
    }
}

fn cases() -> Vec<Case> {
    let lib = package("lib@1.0.0", &["d:lib", "f:lib/a=liba"]);
    let app = package(
        "app@1.0.0",
        &[
            "f:bin/aaa=first",
            "f:bin/app@0755=app one",
            "f:bin/old=old",
            "d:lib",
        ],
    );
    let app2 = package(
        "app@2.0.0",
        &["f:bin/app@0755=app two", "f:bin/new=new", "d:lib@0700"],
    );
    let tool = needing("tool@1.0.0", &["f:bin/tool=t"], &["lib"]);
    let both = [install("lib@1.0.0"), install("app@1.0.0") + " asked"];
    let app_tree = [
        "dir 0755 bin",
        "file 0644 bin/aaa first",
        "file 0755 bin/app app one",
        "file 0644 bin/old old",
        "dir 0755 lib",
        "file 0644 lib/a liba",
    ];
    vec![
        case(
            "a-transaction-is-begun-and-then-done",
            vec![
                begin(FIRST, &both, &[&lib, &app]),
                resume(FIRST, &[&lib, &app]),
            ],
            &["ok", "ok"],
            &app_tree,
            &[
                format!("{} asked by {FIRST}", id("app@1.0.0")),
                format!("{} by {FIRST}", id("lib@1.0.0")),
            ],
            &[format!(
                "{FIRST} done; {} done; {} asked done",
                install("lib@1.0.0"),
                install("app@1.0.0")
            )],
        ),
        case(
            "beginning-writes-nothing-to-the-tree",
            vec![begin(FIRST, &both, &[&lib, &app])],
            &["ok"],
            &[],
            &[],
            &[format!(
                "{FIRST} open; {}; {} asked",
                install("lib@1.0.0"),
                install("app@1.0.0")
            )],
        ),
        case(
            "a-clash-stops-it-before-it-begins",
            vec![
                begin(FIRST, &[install("lib@1.0.0")], &[&lib]),
                resume(FIRST, &[&lib]),
                // with what is installed
                begin(
                    SECOND,
                    &[install("tool@1.0.0")],
                    &[&package("tool@1.0.0", &["f:lib/a=mine"])],
                ),
                // and between two that are coming
                begin(
                    SECOND,
                    &[install("tool@1.0.0"), install("other@1.0.0")],
                    &[
                        &package("tool@1.0.0", &["f:bin/t=1"]),
                        &package("other@1.0.0", &["l:bin/t>x"]),
                    ],
                ),
                resume(SECOND, &[]),
            ],
            &["ok", "ok", "clash", "clash", "no-such-transaction"],
            &["dir 0755 lib", "file 0644 lib/a liba"],
            &[format!("{} by {FIRST}", id("lib@1.0.0"))],
            &[format!("{FIRST} done; {} done", install("lib@1.0.0"))],
        ),
        case(
            "what-is-in-the-way-stops-it-before-it-begins",
            vec![
                put(&["f:bin/app/mine=x"]),
                begin(FIRST, &both, &[&lib, &app]),
                // the tree's own directory is no package's
                begin(
                    FIRST,
                    &[install("tool@1.0.0")],
                    &[&package("tool@1.0.0", &["f:.ops/state.db=x"])],
                ),
                begin(
                    FIRST,
                    &[install("tool@1.0.0")],
                    &[&package("tool@1.0.0", &["d:.ops"])],
                ),
                // a package that is not to be had, and one that is another
                begin(FIRST, &both, &[&lib]),
                begin(FIRST, &[install("app@3.0.0")], &[&app]),
            ],
            &[
                "ok",
                "in-the-way",
                "in-the-way",
                "in-the-way",
                "no-such-package",
                "no-such-package",
            ],
            &[
                "dir 0755 bin",
                "dir 0755 bin/app",
                "file 0644 bin/app/mine x",
            ],
            &[],
            &[],
        ),
        case(
            "a-newer-version-takes-the-place-of-an-older",
            vec![
                begin(FIRST, &both, &[&lib, &app]),
                resume(FIRST, &[&lib, &app]),
                begin(
                    SECOND,
                    &[install("app@2.0.0") + " asked", remove("app@1.0.0")],
                    &[&app2],
                ),
                resume(SECOND, &[&app2]),
            ],
            &["ok", "ok", "ok", "ok"],
            // what only the older one had is gone, and what lib has stays
            &[
                "dir 0755 bin",
                "file 0755 bin/app app two",
                "file 0644 bin/new new",
                "dir 0700 lib",
                "file 0644 lib/a liba",
            ],
            &[
                format!("{} asked by {SECOND}", id("app@2.0.0")),
                format!("{} by {FIRST}", id("lib@1.0.0")),
            ],
            &[
                format!(
                    "{FIRST} done; {} done; {} asked done",
                    install("lib@1.0.0"),
                    install("app@1.0.0")
                ),
                format!(
                    "{SECOND} done; {} asked done; {} asked done",
                    install("app@2.0.0"),
                    remove("app@1.0.0")
                ),
            ],
        ),
        case(
            "the-older-version-removed-before-the-newer-is-installed",
            vec![
                begin(FIRST, &[install("app@1.0.0")], &[&app]),
                resume(FIRST, &[&app]),
                begin(
                    SECOND,
                    &[remove("app@1.0.0"), install("app@2.0.0")],
                    &[&app2],
                ),
                resume(SECOND, &[&app2]),
            ],
            &["ok", "ok", "ok", "ok"],
            &[
                "dir 0755 bin",
                "file 0755 bin/app app two",
                "file 0644 bin/new new",
                "dir 0700 lib",
            ],
            &[format!("{} by {SECOND}", id("app@2.0.0"))],
            &[
                format!("{FIRST} done; {} done", install("app@1.0.0")),
                format!(
                    "{SECOND} done; {} done; {} done",
                    remove("app@1.0.0"),
                    install("app@2.0.0")
                ),
            ],
        ),
        case(
            "a-package-is-removed-and-what-another-has-stays",
            vec![
                begin(FIRST, &both, &[&lib, &app]),
                resume(FIRST, &[&lib, &app]),
                put(&["f:bin/mine=m"]),
                begin(SECOND, &[remove("app@1.0.0")], &[]),
                resume(SECOND, &[]),
                // and then the other, which leaves what nobody's package put there
                begin(THIRD, &[remove("lib@1.0.0")], &[]),
                resume(THIRD, &[]),
            ],
            &["ok", "ok", "ok", "ok", "ok", "ok", "ok"],
            &["dir 0755 bin", "file 0644 bin/mine m"],
            &[],
            &[
                format!(
                    "{FIRST} done; {} done; {} asked done",
                    install("lib@1.0.0"),
                    install("app@1.0.0")
                ),
                format!("{SECOND} done; {} asked done", remove("app@1.0.0")),
                format!("{THIRD} done; {} done", remove("lib@1.0.0")),
            ],
        ),
        case(
            "one-that-did-not-finish-is-taken-up-again",
            vec![
                begin(FIRST, &both, &[&lib, &app]),
                failing(resume(FIRST, &[&lib, &app]), "bin/app"),
                // nothing else changes the tree until it is finished
                begin(SECOND, &[install("lib@1.0.0")], &[&lib]),
                resume(FIRST, &[&lib, &app]),
                // and one that is done is not done again
                resume(FIRST, &[&lib, &app]),
            ],
            &[
                "ok",
                "io",
                "unfinished-transaction",
                "ok",
                "invalid-transaction",
            ],
            &app_tree,
            &[
                format!("{} asked by {FIRST}", id("app@1.0.0")),
                format!("{} by {FIRST}", id("lib@1.0.0")),
            ],
            &[format!(
                "{FIRST} done; {} done; {} asked done",
                install("lib@1.0.0"),
                install("app@1.0.0")
            )],
        ),
        case(
            "one-that-did-not-finish-as-it-stands",
            vec![
                begin(FIRST, &both, &[&lib, &app]),
                failing(resume(FIRST, &[&lib, &app]), "bin/app"),
            ],
            &["ok", "io"],
            // what was done is done, and what the one that failed wrote stays
            &[
                "dir 0755 bin",
                "file 0644 bin/aaa first",
                "dir 0755 lib",
                "file 0644 lib/a liba",
            ],
            &[format!("{} by {FIRST}", id("lib@1.0.0"))],
            &[format!(
                "{FIRST} open; {} done; {} asked",
                install("lib@1.0.0"),
                install("app@1.0.0")
            )],
        ),
        case(
            "one-that-did-not-finish-is-abandoned",
            vec![
                begin(FIRST, &both, &[&lib, &app]),
                failing(resume(FIRST, &[&lib, &app]), "bin/app"),
                abandon(FIRST),
                resume(FIRST, &[&lib, &app]),
                abandon(SECOND),
                // and the tree is changed again
                begin(SECOND, &[remove("lib@1.0.0")], &[]),
                resume(SECOND, &[]),
            ],
            &[
                "ok",
                "io",
                "ok",
                "invalid-transaction",
                "no-such-transaction",
                "ok",
                "ok",
            ],
            // the tree is left as it was: what the failed one wrote is nobody's
            &["dir 0755 bin", "file 0644 bin/aaa first"],
            &[],
            &[
                format!(
                    "{FIRST} abandoned; {} done; {} asked",
                    install("lib@1.0.0"),
                    install("app@1.0.0")
                ),
                format!("{SECOND} done; {} done", remove("lib@1.0.0")),
            ],
        ),
        case(
            "a-transaction-is-reversed",
            vec![
                begin(FIRST, &both, &[&lib, &app]),
                resume(FIRST, &[&lib, &app]),
                reverse(SECOND, FIRST, &[]),
                resume(SECOND, &[]),
            ],
            &["ok", "ok", "ok", "ok"],
            &[],
            &[],
            &[
                format!(
                    "{FIRST} done; {} done; {} asked done",
                    install("lib@1.0.0"),
                    install("app@1.0.0")
                ),
                format!(
                    "{SECOND} done reversing {FIRST}; {} asked done; {} done",
                    remove("app@1.0.0"),
                    remove("lib@1.0.0")
                ),
            ],
        ),
        case(
            "reversing-puts-back-the-build-there-was-as-it-was",
            vec![
                begin(FIRST, &[install("app@1.0.0") + " asked"], &[&app]),
                resume(FIRST, &[&app]),
                begin(
                    SECOND,
                    &[install("app@2.0.0") + " asked", remove("app@1.0.0")],
                    &[&app2],
                ),
                resume(SECOND, &[&app2]),
                reverse(THIRD, SECOND, &[&app]),
                resume(THIRD, &[&app]),
            ],
            &["ok", "ok", "ok", "ok", "ok", "ok"],
            &[
                "dir 0755 bin",
                "file 0644 bin/aaa first",
                "file 0755 bin/app app one",
                "file 0644 bin/old old",
                "dir 0755 lib",
            ],
            &[format!("{} asked by {THIRD}", id("app@1.0.0"))],
            &[
                format!("{FIRST} done; {} asked done", install("app@1.0.0")),
                format!(
                    "{SECOND} done; {} asked done; {} asked done",
                    install("app@2.0.0"),
                    remove("app@1.0.0")
                ),
                format!(
                    "{THIRD} done reversing {SECOND}; {} asked done; {} asked done",
                    install("app@1.0.0"),
                    remove("app@2.0.0")
                ),
            ],
        ),
        case(
            "one-whose-packages-were-changed-since-is-not-reversed",
            vec![
                begin(FIRST, &[install("app@1.0.0")], &[&app]),
                resume(FIRST, &[&app]),
                begin(
                    SECOND,
                    &[install("app@2.0.0"), remove("app@1.0.0")],
                    &[&app2],
                ),
                resume(SECOND, &[&app2]),
                // the first left one build, and another is there now
                reverse(THIRD, FIRST, &[]),
                // the later one is reversed first, and then it can be
                reverse(THIRD, SECOND, &[&app]),
                resume(THIRD, &[&app]),
                reverse(FOURTH, FIRST, &[]),
                resume(FOURTH, &[]),
                // and not a second time
                reverse(FIFTH, FIRST, &[]),
                reverse(FIFTH, FIFTH, &[]),
            ],
            &[
                "ok",
                "ok",
                "ok",
                "ok",
                "not-reversible",
                "ok",
                "ok",
                "ok",
                "ok",
                "not-reversible",
                "no-such-transaction",
            ],
            &[],
            &[],
            &[
                format!("{FIRST} done; {} done", install("app@1.0.0")),
                format!(
                    "{SECOND} done; {} done; {} done",
                    install("app@2.0.0"),
                    remove("app@1.0.0")
                ),
                format!(
                    "{THIRD} done reversing {SECOND}; {} done; {} done",
                    install("app@1.0.0"),
                    remove("app@2.0.0")
                ),
                format!(
                    "{FOURTH} done reversing {FIRST}; {} done",
                    remove("app@1.0.0")
                ),
            ],
        ),
        case(
            "what-a-package-that-stays-needs-is-not-taken-out",
            vec![
                begin(FIRST, &[install("lib@1.0.0")], &[&lib]),
                resume(FIRST, &[&lib]),
                begin(SECOND, &[install("tool@1.0.0")], &[&tool]),
                resume(SECOND, &[&tool]),
                reverse(THIRD, FIRST, &[]),
                // nor what is frozen
                freeze(&["tool"]),
                reverse(THIRD, SECOND, &[]),
            ],
            &["ok", "ok", "ok", "ok", "unsolvable", "ok", "frozen"],
            &[
                "dir 0755 bin",
                "file 0644 bin/tool t",
                "dir 0755 lib",
                "file 0644 lib/a liba",
            ],
            &[
                format!("{} by {FIRST}", id("lib@1.0.0")),
                format!("{} by {SECOND}", id("tool@1.0.0")),
            ],
            &[
                format!("{FIRST} done; {} done", install("lib@1.0.0")),
                format!("{SECOND} done; {} done", install("tool@1.0.0")),
            ],
        ),
        case(
            "one-that-was-abandoned-is-reversed-as-far-as-it-went",
            vec![
                begin(FIRST, &both, &[&lib, &app]),
                failing(resume(FIRST, &[&lib, &app]), "bin/app"),
                // not while it is open
                reverse(SECOND, FIRST, &[]),
                abandon(FIRST),
                reverse(SECOND, FIRST, &[]),
                resume(SECOND, &[]),
            ],
            &["ok", "io", "unfinished-transaction", "ok", "ok", "ok"],
            &["dir 0755 bin", "file 0644 bin/aaa first"],
            &[],
            &[
                format!(
                    "{FIRST} abandoned; {} done; {} asked",
                    install("lib@1.0.0"),
                    install("app@1.0.0")
                ),
                format!(
                    "{SECOND} done reversing {FIRST}; {} done",
                    remove("lib@1.0.0")
                ),
            ],
        ),
        case(
            "one-that-changed-nothing-is-not-reversed",
            vec![
                begin(FIRST, &[install("lib@1.0.0")], &[&lib]),
                abandon(FIRST),
                reverse(SECOND, FIRST, &[]),
            ],
            &["ok", "ok", "not-reversible"],
            &[],
            &[],
            &[format!("{FIRST} abandoned; {}", install("lib@1.0.0"))],
        ),
        case(
            "a-reversal-is-reversed",
            vec![
                begin(FIRST, &[install("lib@1.0.0")], &[&lib]),
                resume(FIRST, &[&lib]),
                reverse(SECOND, FIRST, &[]),
                resume(SECOND, &[]),
                // what it puts back has to be had
                reverse(THIRD, SECOND, &[]),
                reverse(THIRD, SECOND, &[&lib]),
                resume(THIRD, &[&lib]),
            ],
            &["ok", "ok", "ok", "ok", "no-such-package", "ok", "ok"],
            &["dir 0755 lib", "file 0644 lib/a liba"],
            &[format!("{} by {THIRD}", id("lib@1.0.0"))],
            &[
                format!("{FIRST} done; {} done", install("lib@1.0.0")),
                format!(
                    "{SECOND} done reversing {FIRST}; {} done",
                    remove("lib@1.0.0")
                ),
                format!(
                    "{THIRD} done reversing {SECOND}; {} done",
                    install("lib@1.0.0")
                ),
            ],
        ),
    ]
}

vector_tests!("testdata/vectors/tree_changes.json", Layout::Pretty);

#[test]
fn a_tree_that_was_opened_to_read_is_not_changed() {
    use orbital::tree::Access;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("tree");
    let config = TreeConfig::new("linux-arm64".parse::<Platform>().unwrap()).unwrap();
    drop(Tree::init(&root, &config).unwrap());
    let mut tree = Tree::open(&root, Access::ReadOnly).unwrap();
    let id = FIRST.parse().unwrap();
    let mut none = Given {
        packages: &[],
        fail: None,
    };
    let code = |result: orbital::Result<()>| pelz::Code::code(&result.unwrap_err()).to_string();
    assert_eq!(
        code(tree.begin(&id, &[], Policy::Updated, None, &[], &mut none)),
        "read-only"
    );
    assert_eq!(code(tree.resume(&id, &mut none)), "read-only");
    assert_eq!(code(tree.abandon(&id)), "read-only");
    // and it is read
    assert!(tree.state().unwrap().installed().unwrap().is_empty());
}
