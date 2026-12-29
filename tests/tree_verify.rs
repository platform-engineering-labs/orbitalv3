//! Looking at what is in a tree against what is installed, and putting it
//! right, against the rules in `Design.md`.
//!
//! The cases are the cross-implementation test vectors. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(all(feature = "tree", unix))]

mod common;

use orbital::{
    File, Manifest,
    opki::Digest,
    tree::{Contents, Issue, Owners, directories, install_files, repair_files, verify_files},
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

/// One thing that is done, in a directory that starts empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    /// - `put`: what is in `things` is made, as somebody other than a
    ///   package would: `d:<path>` a directory, `f:<path>=<text>` a file,
    ///   in place of one that is there, and `l:<path>><target>` a symlink.
    ///   Directories are made 0755 and files 0644.
    /// - `rm`: the file, symlink or empty directory at `path` is deleted.
    /// - `mode`: what is at `path` is given the permissions `mode`.
    /// - `install`: each package of `manifests` is put in, with each file
    ///   holding the text `contents` has for its path.
    /// - `verify`: the packages of `manifests`, which are all that are
    ///   installed, are looked at. It gives a line for each issue:
    ///   `<name> <path> <fault>`, then ` expected=<…>` and ` found=<…>`
    ///   where the fault has them. What an owner was found to be is a
    ///   machine's own, and is not said.
    /// - `repair`: they are looked at, and what is found is put right, with
    ///   each file's contents from `contents`. With `archive` false, no
    ///   package's contents can be got. It gives a line for each issue,
    ///   `repaired <name> <path> <fault>` or `unrepaired …`.
    op: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    things: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    manifests: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    contents: BTreeMap<String, String>,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    archive: bool,
}

fn yes() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_yes(value: &bool) -> bool {
    *value
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// What each step gave: nothing for one that only does something.
    steps: Vec<Vec<String>>,
    /// What is in the directory at the end, in the order of the paths, and
    /// not through symlinks: `dir <mode> <path>`, `file <mode> <path> <text>`
    /// and `symlink <path> -> <target>`.
    tree: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// Whether owners are looked at and applied, as in a tree that root
    /// owns. The machine then has the users `root` and `app` and the groups
    /// `root`, `admin` and `staff`, and no others, and each is whoever runs
    /// the test.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    owned: bool,
    steps: Vec<Step>,
    expect: Outcome,
}

/// A machine whose users and groups are all whoever runs this.
struct Mine(u32, u32);

impl Owners for Mine {
    fn user(&self, name: &str) -> orbital::Result<Option<u32>> {
        Ok(["root", "app"].contains(&name).then_some(self.0))
    }
    fn group(&self, name: &str) -> orbital::Result<Option<u32>> {
        Ok(["root", "admin", "staff"].contains(&name).then_some(self.1))
    }
}

fn me() -> Mine {
    let id = |flag: &str| -> u32 {
        let out = std::process::Command::new("id").arg(flag).output().unwrap();
        String::from_utf8(out.stdout)
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    };
    Mine(id("-u"), id("-g"))
}

struct Texts(BTreeMap<String, String>);

impl Contents for Texts {
    fn write(&mut self, file: &File, out: &mut dyn Write) -> orbital::Result<()> {
        let text = self.0.get(file.path.as_str()).map_or("", String::as_str);
        out.write_all(text.as_bytes())?;
        Ok(())
    }
}

fn chmod(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn line(issue: &Issue) -> String {
    let mut line = format!(
        "{} {} {}",
        issue.package.name,
        issue.path,
        issue.fault.code()
    );
    if let Some(expected) = issue.fault.expected() {
        line += &format!(" expected={expected}");
    }
    if let Some(found) = issue.fault.found()
        && !matches!(issue.fault.code(), "owner" | "unreadable")
    {
        line += &format!(" found={found}");
    }
    line
}

impl Step {
    fn run(&self, root: &Path, owners: Option<&dyn Owners>) -> Vec<String> {
        let manifests: Vec<Manifest> = self
            .manifests
            .iter()
            .map(|text| Manifest::from_json(text.as_bytes()).unwrap())
            .collect();
        let verify = || -> Vec<Issue> {
            let listed = directories(&manifests);
            manifests
                .iter()
                .flat_map(|manifest| verify_files(root, manifest, owners, &listed).unwrap())
                .collect()
        };
        match self.op.as_str() {
            "put" => {
                for thing in &self.things {
                    let (kind, rest) = thing.split_once(':').unwrap();
                    let (path, more) = match kind {
                        "f" => rest.split_once('=').unwrap(),
                        "l" => rest.split_once('>').unwrap(),
                        _ => (rest, ""),
                    };
                    let place = root.join(path);
                    let mut above = root.to_path_buf();
                    for part in Path::new(path).parent().unwrap().components() {
                        above.push(part);
                        if !above.exists() {
                            std::fs::create_dir(&above).unwrap();
                            chmod(&above, 0o755);
                        }
                    }
                    match kind {
                        "d" => {
                            std::fs::create_dir(&place).unwrap();
                            chmod(&place, 0o755);
                        }
                        "f" => {
                            let _ = std::fs::remove_file(&place);
                            std::fs::write(&place, more).unwrap();
                            chmod(&place, 0o644);
                        }
                        "l" => std::os::unix::fs::symlink(more, &place).unwrap(),
                        other => panic!("{other}"),
                    }
                }
                Vec::new()
            }
            "rm" => {
                let place = root.join(self.path.as_deref().unwrap());
                match std::fs::symlink_metadata(&place).unwrap().is_dir() {
                    true => std::fs::remove_dir(&place).unwrap(),
                    false => std::fs::remove_file(&place).unwrap(),
                }
                Vec::new()
            }
            "mode" => {
                let mode = u32::from_str_radix(self.mode.as_deref().unwrap(), 8).unwrap();
                chmod(&root.join(self.path.as_deref().unwrap()), mode);
                Vec::new()
            }
            "install" => {
                for manifest in &manifests {
                    install_files(root, manifest, &mut Texts(self.contents.clone()), owners)
                        .unwrap();
                }
                Vec::new()
            }
            "verify" => verify().iter().map(line).collect(),
            "repair" => {
                let issues = verify();
                let mut lines = Vec::new();
                for manifest in &manifests {
                    let name = manifest.header().package_name();
                    let of: Vec<Issue> = issues
                        .iter()
                        .filter(|issue| issue.package == name)
                        .cloned()
                        .collect();
                    let done = repair_files(
                        root,
                        manifest,
                        &of,
                        &mut || match self.archive {
                            true => Ok(Box::new(Texts(self.contents.clone())) as Box<dyn Contents>),
                            false => Err("no archive".to_string()),
                        },
                        owners,
                    );
                    lines.extend(
                        done.repaired
                            .iter()
                            .map(|issue| format!("repaired {}", line(issue))),
                    );
                    lines.extend(
                        done.unrepaired
                            .iter()
                            .map(|left| format!("unrepaired {}", line(&left.issue))),
                    );
                }
                lines.sort();
                lines
            }
            other => panic!("unknown step {other}"),
        }
    }
}

/// What is in `dir`.
fn listing(root: &Path, dir: &Path, lines: &mut Vec<(String, String)>) {
    let mut directories = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let place = entry.unwrap().path();
        let path = place
            .strip_prefix(root)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        let found = std::fs::symlink_metadata(&place).unwrap();
        let mode = found.mode() & 0o7777;
        let line = if found.file_type().is_symlink() {
            let target = std::fs::read_link(&place).unwrap();
            format!("symlink {path} -> {}", target.display())
        } else if found.is_dir() {
            directories.push(place.clone());
            format!("dir {mode:04o} {path}")
        } else {
            let text = std::fs::read_to_string(&place).unwrap();
            format!("file {mode:04o} {path} {text}")
        };
        lines.push((path, line));
    }
    for place in directories {
        // one that cannot be read or written is opened up, to list it and
        // so that it can be deleted
        chmod(&place, 0o755);
        listing(root, &place, lines);
    }
}

impl Case {
    fn run(&self) -> Outcome {
        let dir = tempfile::tempdir().unwrap();
        let mine = self.owned.then(me);
        let owners = mine.as_ref().map(|mine| mine as &dyn Owners);
        let steps = self
            .steps
            .iter()
            .map(|step| step.run(dir.path(), owners))
            .collect();
        let mut lines = Vec::new();
        listing(dir.path(), dir.path(), &mut lines);
        lines.sort();
        Outcome {
            steps,
            tree: lines.into_iter().map(|(_, line)| line).collect(),
        }
    }
}

// --- writing a case ---

/// A manifest and the text of its files, from contents written short:
/// `d:<path>`, `f:<path>=<text>` and `l:<path>><target>`, each with `@<mode>`
/// and `%<owner>:<group>` after the path where they are not 0755 for a
/// directory, 0644 for a file, and `root:root`. A file's size and digest are
/// those of its text.
fn package(short: &str, contents: &[&str]) -> (String, BTreeMap<String, String>) {
    let (name, version) = short.split_once('@').unwrap();
    let header = format!(
        r#""v":1,"name":"{name}","version":"{version}_{BUILT}","publisher":"a.example","arch":"arm64","os":"linux","summary":"","description":"","requirements":[],"metadata":{{}}"#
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
        let (rest, owner) = rest.split_once('%').unwrap_or((rest, "root:root"));
        let (owner, group) = owner.split_once(':').unwrap();
        let (path, mode) = match rest.split_once('@') {
            Some((path, mode)) => (path, mode),
            None if kind == "d" => (rest, "0755"),
            None => (rest, "0644"),
        };
        let place = format!(r#""path":"{path}","owner":"{owner}","group":"{group}""#);
        actions.push((
            path.to_string(),
            match kind {
                "d" => format!(r#"{{"type":"Dir",{place},"mode":"{mode}"}}"#),
                "f" => {
                    texts.insert(path.to_string(), more.to_string());
                    format!(
                        r#"{{"type":"File",{place},"mode":"{mode}","digest":"{}","offset":0,"csize":0,"size":{}}}"#,
                        Digest::of(more.as_bytes()),
                        more.len()
                    )
                }
                "l" => format!(r#"{{"type":"SymLink",{place},"target":"{more}"}}"#),
                other => panic!("{other}"),
            },
        ));
    }
    actions.sort();
    let actions: Vec<String> = actions.into_iter().map(|(_, action)| action).collect();
    let text = format!(r#"{{{header},"actions":[{}]}}"#, actions.join(","));
    (
        Manifest::from_json(text.as_bytes()).unwrap().to_json(),
        texts,
    )
}

type Package<'a> = (&'a str, &'a [&'a str]);

fn with(op: &str, packages: &[Package]) -> Step {
    let mut step = Step {
        op: op.to_string(),
        archive: true,
        ..Step::default()
    };
    for (short, contents) in packages {
        let (manifest, texts) = package(short, contents);
        step.manifests.push(manifest);
        step.contents.extend(texts);
    }
    step
}

fn install(packages: &[Package]) -> Step {
    with("install", packages)
}

fn verify(packages: &[Package]) -> Step {
    with("verify", packages)
}

fn repair(packages: &[Package]) -> Step {
    with("repair", packages)
}

/// A repair where no package's archive can be got.
fn repair_without(packages: &[Package]) -> Step {
    Step {
        archive: false,
        ..with("repair", packages)
    }
}

fn put(things: &[&str]) -> Step {
    Step {
        op: "put".to_string(),
        things: things.iter().map(ToString::to_string).collect(),
        archive: true,
        ..Step::default()
    }
}

fn rm(path: &str) -> Step {
    Step {
        op: "rm".to_string(),
        path: Some(path.to_string()),
        archive: true,
        ..Step::default()
    }
}

fn mode(path: &str, mode: &str) -> Step {
    Step {
        op: "mode".to_string(),
        path: Some(path.to_string()),
        mode: Some(mode.to_string()),
        archive: true,
        ..Step::default()
    }
}

fn case(name: &str, steps: Vec<Step>, gave: &[&[&str]], tree: &[&str]) -> Case {
    Case {
        name: name.to_string(),
        owned: false,
        steps,
        expect: Outcome {
            steps: gave
                .iter()
                .map(|lines| lines.iter().map(ToString::to_string).collect())
                .collect(),
            tree: tree.iter().map(ToString::to_string).collect(),
        },
    }
}

fn owned(mut case: Case) -> Case {
    case.owned = true;
    case
}

fn cases() -> Vec<Case> {
    // a directory that is listed, one that is not, a file in each and a
    // symlink
    let app: Package = (
        "app@1.0.0",
        &[
            "d:etc@0750",
            "f:etc/app.conf=conf",
            "f:bin/app@0755=program",
            "l:bin/a>app",
        ],
    );
    let whole: &[&str] = &[
        "dir 0755 bin",
        "symlink bin/a -> app",
        "file 0755 bin/app program",
        "dir 0750 etc",
        "file 0644 etc/app.conf conf",
    ];
    let none: &[&str] = &[];
    vec![
        case(
            "what-was-installed-is-sound",
            vec![install(&[app]), verify(&[app]), repair(&[app])],
            &[none, none, none],
            whole,
        ),
        case(
            "a-file-that-is-gone",
            vec![
                install(&[app]),
                rm("bin/app"),
                verify(&[app]),
                repair(&[app]),
                verify(&[app]),
            ],
            &[
                none,
                none,
                &["app bin/app missing"],
                &["repaired app bin/app missing"],
                none,
            ],
            whole,
        ),
        case(
            "a-file-of-another-length",
            vec![
                install(&[app]),
                put(&["f:etc/app.conf=changed!"]),
                verify(&[app]),
                repair(&[app]),
            ],
            &[
                none,
                none,
                &["app etc/app.conf size expected=4 found=8"],
                &["repaired app etc/app.conf size expected=4 found=8"],
            ],
            whole,
        ),
        case(
            "a-file-of-the-same-length-and-other-contents",
            vec![
                install(&[app]),
                put(&["f:etc/app.conf=CONF"]),
                verify(&[app]),
                repair(&[app]),
            ],
            &[
                none,
                none,
                &["app etc/app.conf contents"],
                &["repaired app etc/app.conf contents"],
            ],
            whole,
        ),
        // what is only the permissions is put right where it is, and takes
        // no archive
        case(
            "permissions-are-put-right-without-the-archive",
            vec![
                install(&[app]),
                mode("bin/app", "0600"),
                mode("etc", "0700"),
                verify(&[app]),
                repair_without(&[app]),
            ],
            &[
                none,
                none,
                none,
                &[
                    "app bin/app mode expected=0755 found=0600",
                    "app etc mode expected=0750 found=0700",
                ],
                &[
                    "repaired app bin/app mode expected=0755 found=0600",
                    "repaired app etc mode expected=0750 found=0700",
                ],
            ],
            whole,
        ),
        // a file with two faults has both said, and is written once
        case(
            "contents-and-permissions-at-once",
            vec![
                install(&[app]),
                put(&["f:bin/app=PROGRAM"]),
                mode("bin/app", "0700"),
                verify(&[app]),
                repair(&[app]),
            ],
            &[
                none,
                none,
                none,
                &[
                    "app bin/app contents",
                    "app bin/app mode expected=0755 found=0700",
                ],
                &[
                    "repaired app bin/app contents",
                    "repaired app bin/app mode expected=0755 found=0700",
                ],
            ],
            whole,
        ),
        // with no archive, what needs one is left, and the rest is done
        case(
            "without-the-archive-a-file-is-not-written",
            vec![
                install(&[app]),
                rm("bin/app"),
                rm("bin/a"),
                mode("etc/app.conf", "0600"),
                repair_without(&[app]),
                verify(&[app]),
            ],
            &[
                none,
                none,
                none,
                none,
                &[
                    "repaired app bin/a missing",
                    "repaired app etc/app.conf mode expected=0644 found=0600",
                    "unrepaired app bin/app missing",
                ],
                &["app bin/app missing"],
            ],
            &[
                "dir 0755 bin",
                "symlink bin/a -> app",
                "dir 0750 etc",
                "file 0644 etc/app.conf conf",
            ],
        ),
        case(
            "a-symlink-that-leads-elsewhere",
            vec![
                install(&[app]),
                rm("bin/a"),
                put(&["l:bin/a>other"]),
                verify(&[app]),
                repair_without(&[app]),
            ],
            &[
                none,
                none,
                none,
                &["app bin/a target expected=app found=other"],
                &["repaired app bin/a target expected=app found=other"],
            ],
            whole,
        ),
        case(
            "a-file-where-a-symlink-is-to-be",
            vec![
                install(&[app]),
                rm("bin/a"),
                put(&["f:bin/a=file"]),
                verify(&[app]),
                repair_without(&[app]),
            ],
            &[
                none,
                none,
                none,
                &["app bin/a wrong-kind found=file"],
                &["repaired app bin/a wrong-kind found=file"],
            ],
            whole,
        ),
        // a symlink to the same contents is not the file
        case(
            "a-symlink-where-a-file-is-to-be",
            vec![
                install(&[app]),
                put(&["f:elsewhere=conf"]),
                rm("etc/app.conf"),
                put(&["l:etc/app.conf>../elsewhere"]),
                verify(&[app]),
                repair(&[app]),
            ],
            &[
                none,
                none,
                none,
                none,
                &["app etc/app.conf wrong-kind found=symlink"],
                &["repaired app etc/app.conf wrong-kind found=symlink"],
            ],
            &[
                "dir 0755 bin",
                "symlink bin/a -> app",
                "file 0755 bin/app program",
                "file 0644 elsewhere conf",
                "dir 0750 etc",
                "file 0644 etc/app.conf conf",
            ],
        ),
        // directories that are gone, one that is listed and one that is
        // not, with what was in them
        case(
            "directories-that-are-gone",
            vec![
                install(&[app]),
                rm("etc/app.conf"),
                rm("etc"),
                rm("bin/app"),
                rm("bin/a"),
                rm("bin"),
                verify(&[app]),
                repair(&[app]),
                verify(&[app]),
            ],
            &[
                none,
                none,
                none,
                none,
                none,
                none,
                &[
                    "app bin missing",
                    "app bin/a missing",
                    "app bin/app missing",
                    "app etc missing",
                    "app etc/app.conf missing",
                ],
                &[
                    "repaired app bin missing",
                    "repaired app bin/a missing",
                    "repaired app bin/app missing",
                    "repaired app etc missing",
                    "repaired app etc/app.conf missing",
                ],
                none,
            ],
            whole,
        ),
        // a file where a directory is to be: what is to be in it is gone
        // with it
        case(
            "a-file-where-a-directory-is-to-be",
            vec![
                install(&[app]),
                rm("etc/app.conf"),
                rm("etc"),
                put(&["f:etc=file"]),
                verify(&[app]),
                repair(&[app]),
            ],
            &[
                none,
                none,
                none,
                none,
                &["app etc wrong-kind found=file", "app etc/app.conf missing"],
                &[
                    "repaired app etc wrong-kind found=file",
                    "repaired app etc/app.conf missing",
                ],
            ],
            whole,
        ),
        // an empty directory where a file is to be gives way
        case(
            "an-empty-directory-where-a-file-is-to-be",
            vec![
                install(&[app]),
                rm("bin/app"),
                put(&["d:bin/app"]),
                verify(&[app]),
                repair(&[app]),
            ],
            &[
                none,
                none,
                none,
                &["app bin/app wrong-kind found=directory"],
                &["repaired app bin/app wrong-kind found=directory"],
            ],
            whole,
        ),
        // and one with something in it does not: it is somebody's
        case(
            "a-directory-with-something-in-it-is-left",
            vec![
                install(&[app]),
                rm("bin/app"),
                put(&["f:bin/app/kept=mine"]),
                repair(&[app]),
            ],
            &[
                none,
                none,
                none,
                &["unrepaired app bin/app wrong-kind found=directory"],
            ],
            &[
                "dir 0755 bin",
                "symlink bin/a -> app",
                "dir 0755 bin/app",
                "file 0644 bin/app/kept mine",
                "dir 0750 etc",
                "file 0644 etc/app.conf conf",
            ],
        ),
        // a directory two packages list is as either has it
        case(
            "a-directory-of-two-packages-is-as-either-has-it",
            vec![
                install(&[
                    ("one@1.0.0", &["d:share@0755", "f:share/one=1"]),
                    ("two@1.0.0", &["d:share@0700", "f:share/two=2"]),
                ]),
                verify(&[
                    ("one@1.0.0", &["d:share@0755", "f:share/one=1"]),
                    ("two@1.0.0", &["d:share@0700", "f:share/two=2"]),
                ]),
                mode("share", "0755"),
                verify(&[
                    ("one@1.0.0", &["d:share@0755", "f:share/one=1"]),
                    ("two@1.0.0", &["d:share@0700", "f:share/two=2"]),
                ]),
                mode("share", "0711"),
                verify(&[
                    ("one@1.0.0", &["d:share@0755", "f:share/one=1"]),
                    ("two@1.0.0", &["d:share@0700", "f:share/two=2"]),
                ]),
            ],
            &[
                none,
                none,
                none,
                none,
                none,
                &[
                    "one share mode expected=0755 found=0711",
                    "two share mode expected=0700 found=0711",
                ],
            ],
            &[
                "dir 0711 share",
                "file 0644 share/one 1",
                "file 0644 share/two 2",
            ],
        ),
        // set-user-id is not applied in a tree that root does not own, and
        // is not looked for there
        case(
            "bits-that-are-not-applied-are-not-looked-for",
            vec![
                install(&[("app@1.0.0", &["f:bin/su@4755=s"])]),
                verify(&[("app@1.0.0", &["f:bin/su@4755=s"])]),
            ],
            &[none, none],
            &["dir 0755 bin", "file 0755 bin/su s"],
        ),
        owned(case(
            "in-a-tree-that-root-owns-they-are",
            vec![
                install(&[("app@1.0.0", &["f:bin/su@4755=s"])]),
                mode("bin/su", "0755"),
                verify(&[("app@1.0.0", &["f:bin/su@4755=s"])]),
                repair_without(&[("app@1.0.0", &["f:bin/su@4755=s"])]),
            ],
            &[
                none,
                none,
                &["app bin/su mode expected=4755 found=0755"],
                &["repaired app bin/su mode expected=4755 found=0755"],
            ],
            &["dir 0755 bin", "file 4755 bin/su s"],
        )),
        // an owner the machine does not have is one the file does not
        // belong to, and cannot be given to
        owned(case(
            "an-owner-the-machine-does-not-have",
            vec![
                install(&[("app@1.0.0", &["f:bin/app=p"])]),
                verify(&[("app@1.0.0", &["f:bin/app%nobody:staff=p"])]),
                repair_without(&[("app@1.0.0", &["f:bin/app%nobody:staff=p"])]),
            ],
            &[
                none,
                &["app bin/app owner expected=nobody:staff"],
                &["unrepaired app bin/app owner expected=nobody:staff"],
            ],
            &["dir 0755 bin", "file 0644 bin/app p"],
        )),
    ]
}

vector_tests!("testdata/vectors/tree_verify.json", Layout::Pretty);
