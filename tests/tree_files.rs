//! Putting a package's files in a tree and taking them out, against the
//! rules in `Design.md`.
//!
//! The cases are the cross-implementation test vectors. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(all(feature = "tree", unix))]

mod common;

use orbital::{
    File, Manifest, Os,
    tree::{Contents, Owners, check_files, group_on, install_files, remove_files},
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
/// empty, and what a file holds is given beside the manifest. Putting files
/// in a tree does not look at a digest, which is for where they come from.
const DIGEST: &str = "sha512:cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e";

/// One thing that is done, in a directory that starts empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    /// - `put`: what is in `things` is made, as somebody other than a
    ///   package would: `d:<path>` a directory, `f:<path>=<text>` a file,
    ///   in place of one that is there, and `l:<path>><target>` a symlink.
    ///   Directories are made 0755 and files 0644.
    /// - `rm`: the file or symlink at `path` is deleted.
    /// - `check`: what would stop the package of `manifest` is looked for.
    /// - `install`: the package of `manifest` is put in, with each file
    ///   holding the text `contents` has for its path.
    /// - `remove`: the package of `manifest` is taken out, apart from the
    ///   paths of `keep`.
    op: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    things: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    manifest: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    contents: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    keep: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// `ok` for each step, or the code of its error.
    steps: Vec<String>,
    /// What is in the directory at the end, in the order of the paths, and
    /// not through symlinks: `dir <mode> <path>`, `file <mode> <path> <text>`
    /// and `symlink <path> -> <target>`.
    tree: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// Whether owners are applied, as in a tree that root owns. The machine
    /// then has the users `root` and `app` and the groups `root`, `admin`
    /// and `staff`, and no others, and each is whoever runs the test.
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

struct Texts<'a>(&'a BTreeMap<String, String>);

impl Contents for Texts<'_> {
    fn write(&mut self, file: &File, out: &mut dyn Write) -> orbital::Result<()> {
        let text = self.0.get(file.path.as_str()).map_or("", String::as_str);
        out.write_all(text.as_bytes())?;
        Ok(())
    }
}

impl Step {
    fn run(&self, root: &Path, owners: Option<&dyn Owners>) -> orbital::Result<()> {
        let manifest = || Manifest::from_json(self.manifest.as_deref().unwrap().as_bytes());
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
                            std::fs::write(&place, more).unwrap();
                            chmod(&place, 0o644);
                        }
                        "l" => std::os::unix::fs::symlink(more, &place).unwrap(),
                        other => panic!("{other}"),
                    }
                }
            }
            "rm" => std::fs::remove_file(root.join(self.path.as_deref().unwrap())).unwrap(),
            "check" => check_files(root, &manifest()?, owners)?,
            "install" => {
                install_files(root, &manifest()?, &mut Texts(&self.contents), owners)?;
            }
            "remove" => {
                let keep = &self.keep;
                remove_files(root, &manifest()?, &mut |path| {
                    Ok(keep.iter().any(|kept| kept == path))
                })?;
            }
            other => panic!("unknown step {other}"),
        }
        Ok(())
    }
}

fn chmod(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// What is in `dir`, and that it is all `mine` where owners are applied.
fn listing(root: &Path, dir: &Path, mine: Option<&Mine>, lines: &mut Vec<(String, String)>) {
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
        if let Some(mine) = mine {
            assert_eq!((found.uid(), found.gid()), (mine.0, mine.1), "{path}");
        }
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
        listing(root, &place, mine, lines);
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
            .map(|step| match step.run(dir.path(), owners) {
                Ok(()) => "ok".to_string(),
                Err(error) => pelz::Code::code(&error).to_string(),
            })
            .collect();
        let mut lines = Vec::new();
        // only what a package put there is the fake machine's
        listing(dir.path(), dir.path(), None, &mut lines);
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
/// directory, 0644 for a file, and `root:root`.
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
                        r#"{{"type":"File",{place},"mode":"{mode}","digest":"{DIGEST}","offset":0,"csize":0,"size":0}}"#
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

fn put(things: &[&str]) -> Step {
    Step {
        op: "put".to_string(),
        things: things.iter().map(ToString::to_string).collect(),
        ..Step::default()
    }
}

fn rm(path: &str) -> Step {
    Step {
        op: "rm".to_string(),
        path: Some(path.to_string()),
        ..Step::default()
    }
}

fn install(short: &str, contents: &[&str]) -> Step {
    let (manifest, texts) = package(short, contents);
    Step {
        op: "install".to_string(),
        manifest: Some(manifest),
        contents: texts,
        ..Step::default()
    }
}

fn check(short: &str, contents: &[&str]) -> Step {
    Step {
        op: "check".to_string(),
        manifest: Some(package(short, contents).0),
        ..Step::default()
    }
}

fn remove(short: &str, contents: &[&str], keep: &[&str]) -> Step {
    Step {
        op: "remove".to_string(),
        manifest: Some(package(short, contents).0),
        keep: keep.iter().map(ToString::to_string).collect(),
        ..Step::default()
    }
}

fn case(name: &str, steps: Vec<Step>, gave: &[&str], tree: &[&str]) -> Case {
    Case {
        name: name.to_string(),
        owned: false,
        steps,
        expect: Outcome {
            steps: gave.iter().map(ToString::to_string).collect(),
            tree: tree.iter().map(ToString::to_string).collect(),
        },
    }
}

fn owned(mut case: Case) -> Case {
    case.owned = true;
    case
}

fn cases() -> Vec<Case> {
    let app: &[&str] = &[
        "d:bin@0750",
        "f:bin/app@0755=hello",
        "l:bin/a>app",
        "f:share/doc/readme=read",
    ];
    let bits: &[&str] = &["f:bin/su@4755=s", "f:bin/g@2755=g", "d:tmp@1777"];
    vec![
        // --- putting a package in ---
        case(
            "a-package-is-put-in-a-tree",
            vec![check("app@1.0.0", app), install("app@1.0.0", app)],
            &["ok", "ok"],
            &[
                "dir 0750 bin",
                "symlink bin/a -> app",
                "file 0755 bin/app hello",
                // directories that are not listed
                "dir 0755 share",
                "dir 0755 share/doc",
                "file 0644 share/doc/readme read",
            ],
        ),
        case(
            "a-directory-that-is-not-listed-beneath-one-that-is",
            vec![
                check("app@1.0.0", &["d:opt@0750", "f:opt/lib/core/so=x"]),
                install("app@1.0.0", &["d:opt@0750", "f:opt/lib/core/so=x"]),
            ],
            &["ok", "ok"],
            &[
                "dir 0750 opt",
                "dir 0755 opt/lib",
                "dir 0755 opt/lib/core",
                "file 0644 opt/lib/core/so x",
            ],
        ),
        case(
            "a-directory-takes-the-place-of-a-file-with-more-beneath-it",
            vec![
                put(&["f:opt=was"]),
                check("app@1.0.0", &["d:opt", "f:opt/lib/so=x"]),
                install("app@1.0.0", &["d:opt", "f:opt/lib/so=x"]),
            ],
            &["ok", "ok", "ok"],
            &["dir 0755 opt", "dir 0755 opt/lib", "file 0644 opt/lib/so x"],
        ),
        case(
            "in-a-users-tree-a-mode-is-its-permissions",
            vec![install("app@1.0.0", bits)],
            &["ok"],
            &[
                "dir 0755 bin",
                "file 0755 bin/g g",
                "file 0755 bin/su s",
                "dir 0777 tmp",
            ],
        ),
        owned(case(
            "where-owners-are-applied-a-mode-is-whole",
            vec![install("app@1.0.0", bits)],
            &["ok"],
            &[
                "dir 0755 bin",
                "file 2755 bin/g g",
                "file 4755 bin/su s",
                "dir 1777 tmp",
            ],
        )),
        owned(case(
            "owners-and-groups-are-applied",
            vec![install(
                "app@1.0.0",
                &[
                    "d:bin%app:staff",
                    "f:bin/app%app:admin=a",
                    "l:bin/l%root:staff>app",
                ],
            )],
            &["ok"],
            &[
                "dir 0755 bin",
                "file 0644 bin/app a",
                "symlink bin/l -> app",
            ],
        )),
        owned(case(
            "a-user-or-a-group-the-machine-does-not-have",
            vec![
                put(&["f:keep=x"]),
                check("app@1.0.0", &["f:bin/app%ghost:root"]),
                // nothing is written, not what comes before it either
                install("app@1.0.0", &["f:aaa=first", "f:bin/app%ghost:root"]),
                install("app@1.0.0", &["d:bin%root:ghosts"]),
                install("app@1.0.0", &["l:bin%ghost:root>x"]),
            ],
            &[
                "ok",
                "no-such-owner",
                "no-such-owner",
                "no-such-owner",
                "no-such-owner",
            ],
            &["file 0644 keep x"],
        )),
        case(
            "in-a-users-tree-owners-are-not-looked-for",
            vec![install("app@1.0.0", &["f:app%ghost:ghosts=a"])],
            &["ok"],
            &["file 0644 app a"],
        ),
        case(
            "a-directory-that-cannot-be-written-receives-its-contents",
            vec![install(
                "app@1.0.0",
                &["d:ro@0500", "f:ro/a@0400=1", "d:ro/in@0000"],
            )],
            &["ok"],
            &["dir 0500 ro", "file 0400 ro/a 1", "dir 0000 ro/in"],
        ),
        // --- what is there already ---
        case(
            "what-is-there-is-replaced",
            vec![
                put(&[
                    "f:bin/app=old",
                    "l:bin/link>old",
                    "f:etc/conf=mine",
                    "l:lib>elsewhere",
                    "d:empty",
                    "f:dir=was a file",
                ]),
                install(
                    "app@1.0.0",
                    &[
                        "f:bin/app=new",
                        "f:bin/link=a file now",
                        // a directory that is there stays, with what is in it
                        "d:etc@0700",
                        "d:lib",
                        "f:lib/x=x",
                        // an empty directory gives way
                        "l:empty>bin",
                        "d:dir",
                    ],
                ),
            ],
            &["ok", "ok"],
            &[
                "dir 0755 bin",
                "file 0644 bin/app new",
                "file 0644 bin/link a file now",
                "dir 0755 dir",
                "symlink empty -> bin",
                "dir 0700 etc",
                "file 0644 etc/conf mine",
                "dir 0755 lib",
                "file 0644 lib/x x",
            ],
        ),
        case(
            "a-directory-with-something-in-it-is-in-the-way",
            vec![
                put(&["f:bin/app/mine=x"]),
                check("app@1.0.0", &["f:bin/app"]),
                // nothing is written, not what comes before it either
                install("app@1.0.0", &["f:aaa=first", "f:bin/app=a"]),
                install("app@1.0.0", &["l:bin/app>x"]),
            ],
            &["ok", "in-the-way", "in-the-way", "in-the-way"],
            &[
                "dir 0755 bin",
                "dir 0755 bin/app",
                "file 0644 bin/app/mine x",
            ],
        ),
        case(
            "what-a-package-has-something-in-is-a-directory",
            vec![
                put(&["f:share=x", "l:dangling>nowhere", "d:real", "l:via>real"]),
                install("app@1.0.0", &["f:share/doc/a=1"]),
                install("app@1.0.0", &["f:dangling/a=1"]),
                // a symlink that leads to a directory is one
                install("app@1.0.0", &["f:via/a=1"]),
            ],
            &["ok", "in-the-way", "in-the-way", "ok"],
            &[
                "symlink dangling -> nowhere",
                "dir 0755 real",
                "file 0644 real/a 1",
                "file 0644 share x",
                "symlink via -> real",
            ],
        ),
        // --- taking a package out ---
        case(
            "a-package-is-taken-out",
            vec![
                install("app@1.0.0", app),
                put(&["f:bin/mine=m"]),
                remove("app@1.0.0", app, &[]),
            ],
            // a directory with something in it stays, listed or not
            &["ok", "ok", "ok"],
            &["dir 0750 bin", "file 0644 bin/mine m"],
        ),
        case(
            "what-is-kept-stays",
            vec![
                install(
                    "app@1.0.0",
                    &["d:bin", "f:bin/app=a", "f:bin/tool=t", "d:var", "d:log"],
                ),
                remove(
                    "app@1.0.0",
                    &["d:bin", "f:bin/app=a", "f:bin/tool=t", "d:var", "d:log"],
                    &["bin", "bin/tool", "log"],
                ),
            ],
            &["ok", "ok"],
            &["dir 0755 bin", "file 0644 bin/tool t", "dir 0755 log"],
        ),
        case(
            "what-is-gone-or-changed",
            vec![
                install(
                    "app@1.0.0",
                    &["f:bin/app=a", "f:bin/b=b", "d:data", "f:x=1", "l:l>x"],
                ),
                // deleted by somebody, changed, filled, and made a directory
                rm("bin/b"),
                put(&["f:bin/app=changed", "f:data/user=u"]),
                rm("x"),
                put(&["f:x/y=1"]),
                remove(
                    "app@1.0.0",
                    &["f:bin/app=a", "f:bin/b=b", "d:data", "f:x=1", "l:l>x"],
                    &[],
                ),
                // and again, with all of it gone
                remove(
                    "app@1.0.0",
                    &["f:bin/app=a", "f:bin/b=b", "d:data", "f:x=1", "l:l>x"],
                    &[],
                ),
            ],
            &["ok", "ok", "ok", "ok", "ok", "ok", "ok"],
            &[
                "dir 0755 data",
                "file 0644 data/user u",
                "dir 0755 x",
                "file 0644 x/y 1",
            ],
        ),
        case(
            "a-newer-version-in-place-of-an-older",
            vec![
                install(
                    "app@1.0.0",
                    &["f:bin/app=1", "f:bin/old=o", "d:lib", "d:gone"],
                ),
                install("app@2.0.0", &["f:bin/app=2", "f:bin/new=n", "d:lib@0700"]),
                // the newer one's paths are kept
                remove(
                    "app@1.0.0",
                    &["f:bin/app=1", "f:bin/old=o", "d:lib", "d:gone"],
                    &["bin", "bin/app", "bin/new", "lib"],
                ),
            ],
            &["ok", "ok", "ok"],
            &[
                "dir 0755 bin",
                "file 0644 bin/app 2",
                "file 0644 bin/new n",
                "dir 0700 lib",
            ],
        ),
    ]
}

vector_tests!("testdata/vectors/tree_files.json", Layout::Pretty);

#[test]
fn on_a_mac_the_group_root_is_admin() {
    assert_eq!(group_on(Os::Darwin, "root"), "admin");
    assert_eq!(group_on(Os::Linux, "root"), "root");
    assert_eq!(group_on(Os::Darwin, "staff"), "staff");
    assert_eq!(group_on(Os::Darwin, "admin"), "admin");
}

#[test]
fn the_machine_says_which_users_and_groups_it_has() {
    use orbital::tree::MachineOwners;
    let mine = me();
    assert_eq!(MachineOwners.user("root").unwrap(), Some(0));
    assert_eq!(MachineOwners.user("no-such-user-here").unwrap(), None);
    assert_eq!(MachineOwners.group("no-such-group-here").unwrap(), None);
    // the group that `root` is on this machine is one it has
    let group = group_on(
        if cfg!(target_os = "macos") {
            Os::Darwin
        } else {
            Os::Linux
        },
        "root",
    );
    assert!(MachineOwners.group(group).unwrap().is_some());
    let _ = mine;
}

#[test]
fn what_is_put_in_is_the_fake_machines_where_owners_are_applied() {
    let dir = tempfile::tempdir().unwrap();
    let mine = me();
    let (manifest, texts) = package("app@1.0.0", &["d:bin", "f:bin/app=a", "l:bin/l>app"]);
    let manifest = Manifest::from_json(manifest.as_bytes()).unwrap();
    install_files(dir.path(), &manifest, &mut Texts(&texts), Some(&mine)).unwrap();
    let mut lines = Vec::new();
    listing(dir.path(), dir.path(), Some(&mine), &mut lines);
    assert_eq!(lines.len(), 3);
    // and nothing is left beside what was put in place
    assert!(lines.iter().all(|(path, _)| !path.contains(".ops-")));
}

#[test]
fn a_template_is_passed_over_until_a_tree_is_configured() {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let root = dir.path();
    let (with, texts) = package("app@1.0.0", &["f:share/app.conf.otpl"]);
    // the same package with a template, written where no directory is listed
    let with = with.replacen(
        r#"{"type":"File""#,
        r#"{"type":"Template","path":"etc/app.conf","owner":"nobody-there","group":"nobody-there","mode":"0644","name":"app.conf","source":"share/app.conf.otpl"},{"type":"File""#,
        1,
    );
    let manifest = Manifest::from_json(with.as_bytes()).unwrap();
    assert_eq!(manifest.contents().count(), 2);

    // its owner is not looked for, and nothing is made for it
    let mine = me();
    check_files(root, &manifest, Some(&mine)).unwrap();
    install_files(root, &manifest, &mut Texts(&texts), None).unwrap();
    assert!(root.join("share/app.conf.otpl").is_file());
    assert!(!root.join("etc").exists());
    let listed = orbital::tree::directories([&manifest]);
    let issues = orbital::tree::verify_files(root, &manifest, None, &listed).unwrap();
    assert!(issues.is_empty(), "{}", issues.len());

    // and what is at its path is not the package's to take out
    std::fs::create_dir(root.join("etc")).unwrap();
    std::fs::write(root.join("etc/app.conf"), "port = 1\n").unwrap();
    check_files(root, &manifest, None).unwrap();
    remove_files(root, &manifest, &mut |_| Ok(false)).unwrap();
    assert!(!root.join("share").exists());
    assert!(root.join("etc/app.conf").is_file());
}
