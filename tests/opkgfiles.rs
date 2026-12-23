//! Opkgfiles against the rules in `Design.md`: what one evaluates to, and
//! what is refused.
//!
//! The cases are the cross-implementation test vectors. After changing them,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(feature = "pkl")]

mod common;

use orbital::{
    BuildTime, Platform,
    build::{Declared, Spec},
    opkgfile::{self, Options},
};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// When every case is built: 2026-12-21T09:30:00Z.
const BUILT: i64 = 1_797_845_400;

/// What evaluating an Opkgfile gives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Outcome {
    /// `ok`, or an error code.
    result: String,
    /// For `ok`: the header, as JSON text in its one form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    header: Option<String>,
    /// For `ok`: the actions declared, in the order they are declared. Each
    /// has its `type` and `path`, and what it states of `owner`, `group`,
    /// `mode` (four octal digits) and `target`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    actions: Option<Vec<Value>>,
}

impl Outcome {
    fn ok(header: String, actions: Vec<Value>) -> Outcome {
        Outcome {
            result: "ok".to_string(),
            header: Some(header),
            actions: Some(actions),
        }
    }

    fn err(code: &str) -> Outcome {
        Outcome {
            result: code.to_string(),
            header: None,
            actions: None,
        }
    }

    fn of(spec: Spec) -> Outcome {
        let actions = spec
            .actions
            .iter()
            .map(|action| {
                let (kind, path, owner, group, mode, target) = match action {
                    Declared::Dir {
                        path,
                        owner,
                        group,
                        mode,
                    } => ("Dir", path, owner, group, mode, None),
                    Declared::File {
                        path,
                        owner,
                        group,
                        mode,
                    } => ("File", path, owner, group, mode, None),
                    Declared::SymLink {
                        path,
                        owner,
                        group,
                        target,
                    } => ("SymLink", path, owner, group, &None, Some(target)),
                };
                let mut stated = serde_json::Map::new();
                stated.insert("type".to_string(), json!(kind));
                stated.insert("path".to_string(), json!(path.as_str()));
                if let Some(owner) = owner {
                    stated.insert("owner".to_string(), json!(owner.as_str()));
                }
                if let Some(group) = group {
                    stated.insert("group".to_string(), json!(group.as_str()));
                }
                if let Some(mode) = mode {
                    stated.insert("mode".to_string(), json!(mode.to_string()));
                }
                if let Some(target) = target {
                    stated.insert("target".to_string(), json!(target.as_str()));
                }
                Value::Object(stated)
            })
            .collect();
        Outcome::ok(spec.header.to_json().unwrap(), actions)
    }
}

/// Evaluating the Opkgfile `source`, built for `os` and `arch`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// The Opkgfile's text.
    source: String,
    /// Other files beside the Opkgfile, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    files: BTreeMap<String, String>,
    /// The environment the Opkgfile is evaluated with.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    environment: BTreeMap<String, String>,
    os: String,
    arch: String,
    expect: Outcome,
}

impl Case {
    fn run(&self) -> Outcome {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in &self.files {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let path = dir.path().join(opkgfile::FILE_NAME);
        std::fs::write(&path, &self.source).unwrap();
        let options = Options {
            platform: Platform::new(self.os.parse().unwrap(), self.arch.parse().unwrap()).unwrap(),
            environment: self.environment.clone(),
            build_time: BuildTime::from_unix_seconds(BUILT).unwrap(),
        };
        match opkgfile::load(&path, &options) {
            Ok(spec) => Outcome::of(spec),
            Err(err) => Outcome::err(pelz::Code::code(&err)),
        }
    }
}

/// The header of the smallest Opkgfile, built for darwin and arm64.
const HEADER: &str = concat!(
    r#"{"v":1,"name":"formae","version":"1.2.3_20261221T093000Z","publisher":"platform.engineering","#,
    r#""arch":"arm64","os":"darwin","summary":"","description":"","requirements":[],"metadata":{}}"#
);

/// `HEADER` with one piece of text swapped for another.
fn header_with(from: &str, to: &str) -> String {
    assert!(HEADER.contains(from), "{from}");
    HEADER.replacen(from, to, 1)
}

/// The smallest Opkgfile, followed by `more`.
fn opkgfile(more: &str) -> String {
    format!(
        r#"amends "orbital:/opkg.pkl"

import "pkl:semver"
import "orbital:/action.pkl"
import "orbital:/requirement.pkl"

name = "formae"
version = semver.Version("1.2.3")
publisher = "platform.engineering"
{more}"#
    )
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    let mut add = |name: &str,
                   source: String,
                   files: &[(&str, &str)],
                   environment: &[(&str, &str)],
                   platform: (&str, &str),
                   expect: Outcome| {
        let pairs = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect()
        };
        out.push(Case {
            name: name.to_string(),
            source,
            files: pairs(files),
            environment: pairs(environment),
            os: platform.0.to_string(),
            arch: platform.1.to_string(),
            expect,
        });
    };
    let mac = ("darwin", "arm64");
    macro_rules! case {
        ($name:expr, $source:expr, $expect:expr $(,)?) => {
            add($name, $source, &[], &[], mac, $expect)
        };
    }

    // --- what an Opkgfile evaluates to ---

    case!(
        "smallest",
        opkgfile(""),
        Outcome::ok(HEADER.to_string(), vec![]),
    );
    case!(
        "every-field",
        opkgfile(
            r#"originator = "example.org"
license = "Apache-2.0"
summary = "Infrastructure as code"
description = """
  Infrastructure as code,
  for people.
  """
metadata {
  ["ops"] {
    ["channel"] = "stable"
    ["a"] = ""
  }
  ["build"] {
    ["commit"] = "27f9766"
  }
}
"#,
        ),
        Outcome::ok(
            concat!(
                r#"{"v":1,"name":"formae","version":"1.2.3_20261221T093000Z","publisher":"platform.engineering","#,
                r#""originator":"example.org","license":"Apache-2.0","arch":"arm64","os":"darwin","#,
                r#""summary":"Infrastructure as code","description":"Infrastructure as code,\nfor people.","#,
                r#""requirements":[],"metadata":{"build":{"commit":"27f9766"},"ops":{"a":"","channel":"stable"}}}"#
            )
            .to_string(),
            vec![],
        ),
    );
    case!(
        "a-prerelease",
        opkgfile("").replace("1.2.3", "1.2.3-rc.1"),
        Outcome::ok(header_with("1.2.3_", "1.2.3-rc.1_"), vec![]),
    );
    case!(
        "requirements",
        opkgfile(
            r#"requirements {
  // a name alone is a package of the same publisher
  new { name = "pkl"; method = "depends" }
  new { name = "other.example/tool"; method = "depends"; operator = "GTE"; version = semver.Version("2.0.0") }
  new { name = "formae-legacy"; method = "conflicts"; operator = "ANY" }
  new { name = "iac"; method = "provides"; operator = "EQ"; version = semver.Version("1.0.0") }
  new { name = "platform.engineering/agent"; method = "depends"; operator = "EQ"; version = semver.Version("0.9.0-beta.2") }
}
"#,
        ),
        Outcome::ok(
            header_with(
                r#""requirements":[]"#,
                concat!(
                    r#""requirements":["#,
                    r#"{"name":"other.example/tool","method":"depends","operator":"GTE","version":"2.0.0"},"#,
                    r#"{"name":"platform.engineering/agent","method":"depends","operator":"EQ","version":"0.9.0-beta.2"},"#,
                    r#"{"name":"platform.engineering/formae-legacy","method":"conflicts","operator":"ANY"},"#,
                    r#"{"name":"platform.engineering/iac","method":"provides","operator":"EQ","version":"1.0.0"},"#,
                    r#"{"name":"platform.engineering/pkl","method":"depends","operator":"ANY"}]"#
                ),
            ),
            vec![],
        ),
    );
    // as Opkgfiles written for the format before this one have them
    case!(
        "requirements-as-a-typed-listing",
        opkgfile(
            r#"requirements = new Listing<requirement.Requirement> {
  new {
    name = "pkl"
    method = "depends"
    operator = "ANY"
  }
}
"#,
        ),
        Outcome::ok(
            header_with(
                r#""requirements":[]"#,
                r#""requirements":[{"name":"platform.engineering/pkl","method":"depends","operator":"ANY"}]"#,
            ),
            vec![],
        ),
    );
    case!(
        "actions",
        opkgfile(
            r#"actions {
  new action.File { path = "bin/ops"; owner = "ops"; mode = 0o4755 }
  new action.Dir { path = "var/log"; group = "adm"; mode = 0o750 }
  new action.Dir { path = "etc" }
  new action.SymLink { path = "current"; target = "../releases/1.2.3" }
  new action.File { path = "share/README" }
  new action.Dir { path = "tmp"; owner = "root"; group = "root"; mode = 0 }
}
"#,
        ),
        Outcome::ok(
            HEADER.to_string(),
            vec![
                json!({"type": "File", "path": "bin/ops", "owner": "ops", "mode": "4755"}),
                json!({"type": "Dir", "path": "var/log", "group": "adm", "mode": "0750"}),
                json!({"type": "Dir", "path": "etc"}),
                json!({"type": "SymLink", "path": "current", "target": "../releases/1.2.3"}),
                json!({"type": "File", "path": "share/README"}),
                json!({"type": "Dir", "path": "tmp", "owner": "root", "group": "root", "mode": "0000"}),
            ],
        ),
    );
    add(
        "built-for-another-platform",
        opkgfile(""),
        &[],
        &[],
        ("linux", "x8664"),
        Outcome::ok(
            header_with(
                r#""arch":"arm64","os":"darwin""#,
                r#""arch":"x8664","os":"linux""#,
            ),
            vec![],
        ),
    );
    case!(
        "a-platform-stated-in-the-file",
        opkgfile("os = \"all\"\narch = \"all\"\n"),
        Outcome::ok(
            header_with(
                r#""arch":"arm64","os":"darwin""#,
                r#""arch":"all","os":"all""#,
            ),
            vec![],
        ),
    );
    add(
        "from-the-environment",
        opkgfile("originator = read(\"env:OPS_ORIGINATOR\")\nlicense = read?(\"env:NOT_SET\")\n")
            .replace(
                r#"semver.Version("1.2.3")"#,
                r#"semver.Version(read("env:VERSION"))"#,
            ),
        &[],
        &[("VERSION", "4.5.6"), ("OPS_ORIGINATOR", "example.org")],
        mac,
        Outcome::ok(
            header_with(
                r#""1.2.3_20261221T093000Z","publisher":"platform.engineering","#,
                r#""4.5.6_20261221T093000Z","publisher":"platform.engineering","originator":"example.org","#,
            ),
            vec![],
        ),
    );
    add(
        "a-file-read-beside-it",
        opkgfile("license = read(\"LICENSE.txt\").text.trim()\n"),
        &[("LICENSE.txt", "Apache-2.0\n")],
        &[],
        mac,
        Outcome::ok(
            header_with(
                r#""publisher":"platform.engineering","#,
                r#""publisher":"platform.engineering","license":"Apache-2.0","#,
            ),
            vec![],
        ),
    );
    add(
        "a-file-beside-it",
        opkgfile("import \"plugin.pkl\"\nsummary = plugin.summary\n")
            // imports come before the members
            .replacen(
                "import \"pkl:semver\"",
                "import \"pkl:semver\"\nimport \"plugin.pkl\"",
                1,
            )
            .replacen("\nimport \"plugin.pkl\"\nsummary", "\nsummary", 1),
        &[("plugin.pkl", "summary = \"A plugin\"\n")],
        &[],
        mac,
        Outcome::ok(
            header_with(r#""summary":"""#, r#""summary":"A plugin""#),
            vec![],
        ),
    );

    // --- what Pkl refuses ---

    for (name, source) in [
        ("not-pkl", "this is not pkl {".to_string()),
        ("no-name", opkgfile("").replace("name = \"formae\"\n", "")),
        (
            "no-version",
            opkgfile("").replace("version = semver.Version(\"1.2.3\")\n", ""),
        ),
        (
            "no-publisher",
            opkgfile("").replace("publisher = \"platform.engineering\"\n", ""),
        ),
        ("name-not-a-string", opkgfile("").replace("\"formae\"", "5")),
        // a version is a semver value, not text
        (
            "version-as-a-string",
            opkgfile("").replace("semver.Version(\"1.2.3\")", "\"1.2.3\""),
        ),
        ("version-not-semver", opkgfile("").replace("1.2.3", "1.2")),
        (
            "an-unknown-property",
            opkgfile("homepage = \"https://example.org\"\n"),
        ),
        ("an-unknown-os", opkgfile("os = \"windows\"\n")),
        ("an-unknown-arch", opkgfile("arch = \"riscv\"\n")),
        (
            "an-unknown-method",
            opkgfile("requirements { new { name = \"pkl\"; method = \"suggests\" } }\n"),
        ),
        (
            "an-unknown-operator",
            opkgfile(
                "requirements { new { name = \"pkl\"; method = \"depends\"; operator = \"GT\" } }\n",
            ),
        ),
        (
            "a-requirement-without-a-method",
            opkgfile("requirements { new { name = \"pkl\" } }\n"),
        ),
        (
            "a-mode-out-of-range",
            opkgfile("actions { new action.Dir { path = \"bin\"; mode = 0o10000 } }\n"),
        ),
        (
            "a-mode-below-zero",
            opkgfile("actions { new action.Dir { path = \"bin\"; mode = -1 } }\n"),
        ),
        (
            "a-mode-as-a-string",
            opkgfile("actions { new action.Dir { path = \"bin\"; mode = \"0755\" } }\n"),
        ),
        (
            "an-action-without-a-path",
            opkgfile("actions { new action.Dir {} }\n"),
        ),
        (
            "a-symlink-without-a-target",
            opkgfile("actions { new action.SymLink { path = \"current\" } }\n"),
        ),
        (
            "an-action-of-no-kind",
            opkgfile("actions { new action.Action { path = \"bin\" } }\n"),
        ),
        (
            "a-target-on-a-file",
            opkgfile("actions { new action.File { path = \"bin/ops\"; target = \"x\" } }\n"),
        ),
        (
            "an-action-stating-its-type",
            opkgfile("actions { new action.File { path = \"bin/ops\"; type = \"Dir\" } }\n"),
        ),
        (
            "metadata-not-of-strings",
            opkgfile("metadata { [\"ops\"] { [\"n\"] = 5 } }\n"),
        ),
        (
            "an-environment-variable-that-is-not-given",
            opkgfile("license = read(\"env:HOME\")\n"),
        ),
        (
            "a-module-from-the-network",
            opkgfile("license = import(\"https://pkl.invalid/license.pkl\").license\n"),
        ),
        (
            "a-module-from-a-package",
            opkgfile(
                "license = import(\"package://pkl.invalid/license@1.0.0#/license.pkl\").license\n",
            ),
        ),
        (
            "a-file-that-is-not-there",
            opkgfile("license = import(\"missing.pkl\").license\n"),
        ),
        // what `read` may name is as limited as what may be imported
        (
            "a-resource-from-the-network",
            opkgfile("license = read(\"https://pkl.invalid/license.txt\").text\n"),
        ),
        (
            "a-resource-from-a-package",
            opkgfile("license = read(\"package://pkl.invalid/license@1.0.0#/license.txt\").text\n"),
        ),
    ] {
        case!(name, source, Outcome::err("pkl"));
    }

    // --- what Pkl lets through and a rule refuses ---

    for (name, source, code) in [
        (
            "name-in-uppercase",
            opkgfile("").replace("\"formae\"", "\"Formae\""),
            "invalid-name",
        ),
        (
            "name-empty",
            opkgfile("").replace("\"formae\"", "\"\""),
            "invalid-name",
        ),
        (
            "name-with-a-publisher",
            opkgfile("").replace("\"formae\"", "\"platform.engineering/formae\""),
            "invalid-name",
        ),
        // an operating system and an architecture that are no platform
        (
            "darwin-on-x8664",
            opkgfile("os = \"darwin\"\narch = \"x8664\"\n"),
            "invalid-platform",
        ),
        // the build is for arm64, and nothing is for arm64 on every system
        (
            "every-os-on-one-arch",
            opkgfile("os = \"all\"\n"),
            "invalid-platform",
        ),
        // an empty module is Pkl, and says nothing of what a package needs
        ("empty", String::new(), "invalid-opkgfile"),
        // which build it is comes from the build time, not from the version
        (
            "version-with-build-metadata",
            opkgfile("").replace("1.2.3", "1.2.3+5"),
            "invalid-version",
        ),
        (
            "publisher-not-a-domain",
            opkgfile("").replace("platform.engineering", "Platform Engineering"),
            "invalid-domain",
        ),
        (
            "summary-with-a-newline",
            opkgfile("summary = \"one\\ntwo\"\n"),
            "invalid-header",
        ),
        (
            "license-empty",
            opkgfile("license = \"\"\n"),
            "invalid-header",
        ),
        (
            "a-requirement-twice",
            opkgfile(
                "requirements {\n  new { name = \"pkl\"; method = \"depends\" }\n  new { name = \"platform.engineering/pkl\"; method = \"depends\" }\n}\n",
            ),
            "invalid-header",
        ),
        (
            "depends-on-itself",
            opkgfile("requirements { new { name = \"formae\"; method = \"depends\" } }\n"),
            "invalid-header",
        ),
        (
            "provides-a-name-of-another-publisher",
            opkgfile(
                "requirements { new { name = \"other.example/iac\"; method = \"provides\" } }\n",
            ),
            "invalid-header",
        ),
        (
            "a-version-with-any",
            opkgfile(
                "requirements { new { name = \"pkl\"; method = \"depends\"; version = semver.Version(\"1.0.0\") } }\n",
            ),
            "invalid-requirement",
        ),
        (
            "no-version-with-gte",
            opkgfile(
                "requirements { new { name = \"pkl\"; method = \"depends\"; operator = \"GTE\" } }\n",
            ),
            "invalid-requirement",
        ),
        (
            "provides-with-gte",
            opkgfile(
                "requirements { new { name = \"iac\"; method = \"provides\"; operator = \"GTE\"; version = semver.Version(\"1.0.0\") } }\n",
            ),
            "invalid-requirement",
        ),
        (
            "a-requirement-on-a-bad-name",
            opkgfile("requirements { new { name = \"Pkl\"; method = \"depends\" } }\n"),
            "invalid-name",
        ),
        (
            "a-requirement-with-build-metadata",
            opkgfile(
                "requirements { new { name = \"pkl\"; method = \"depends\"; operator = \"EQ\"; version = semver.Version(\"1.0.0+7\") } }\n",
            ),
            "invalid-version",
        ),
        (
            "a-path-that-leaves-the-tree",
            opkgfile("actions { new action.Dir { path = \"../etc\" } }\n"),
            "invalid-path",
        ),
        (
            "an-absolute-path",
            opkgfile("actions { new action.File { path = \"/bin/ops\" } }\n"),
            "invalid-path",
        ),
        (
            "an-owner-with-a-colon",
            opkgfile("actions { new action.Dir { path = \"bin\"; owner = \"root:wheel\" } }\n"),
            "invalid-owner",
        ),
        (
            "a-target-that-is-empty",
            opkgfile("actions { new action.SymLink { path = \"current\"; target = \"\" } }\n"),
            "invalid-path",
        ),
    ] {
        case!(name, source, Outcome::err(code));
    }

    out
}

vector_tests!("testdata/vectors/opkgfiles.json", Layout::Pretty);

mod building {
    use super::*;
    use orbital::{
        Action,
        archive::Archive,
        build::{Builder, Defaults, Undeclared},
    };
    use std::{fs, io::Cursor};

    #[test]
    fn an_opkgfile_and_a_directory_make_a_package() {
        let project = tempfile::tempdir().unwrap();
        let at = |path: &str| project.path().join(path);
        fs::create_dir_all(at("dist/bin")).unwrap();
        fs::write(at("dist/bin/ops"), b"#!/bin/sh\necho ops\n").unwrap();
        fs::write(at("dist/README"), b"Orbital\n").unwrap();
        fs::write(
            at("Opkgfile"),
            opkgfile(
                r#"summary = "Infrastructure as code"
actions {
  new action.File { path = "bin/ops"; mode = 0o755 }
  new action.Dir { path = "var/log"; mode = 0o750 }
}
"#,
            ),
        )
        .unwrap();

        let options = Options {
            platform: Platform::new("linux".parse().unwrap(), "x8664".parse().unwrap()).unwrap(),
            environment: BTreeMap::new(),
            build_time: BuildTime::from_unix_seconds(BUILT).unwrap(),
        };
        let spec = opkgfile::load(&at("Opkgfile"), &options).unwrap();
        let builder =
            Builder::from_spec(spec, &at("dist"), &Defaults::default(), Undeclared::Include)
                .unwrap();
        let (manifest, path) = builder.write_into(project.path()).unwrap();
        assert_eq!(
            path.file_name().unwrap(),
            "formae@1.2.3_20261221T093000Z-linux-x8664.opkg"
        );

        let mut archive = Archive::open(Cursor::new(fs::read(&path).unwrap())).unwrap();
        assert_eq!(archive.manifest(), &manifest);
        archive.check_contents().unwrap();
        let paths: Vec<String> = manifest
            .contents()
            .map(|action| match action {
                Action::Dir(dir) => format!("{}/ {}", dir.path, dir.mode),
                Action::File(file) => format!("{} {}", file.path, file.mode),
                _ => unreachable!(),
            })
            .collect();
        let found = |path: &str| {
            use std::os::unix::fs::PermissionsExt;
            format!(
                "{:04o}",
                fs::metadata(at(path)).unwrap().permissions().mode() & 0o777
            )
        };
        assert_eq!(
            paths,
            [
                format!("README {}", found("dist/README")),
                format!("bin/ {}", found("dist/bin")),
                "bin/ops 0755".to_string(),
                "var/log/ 0750".to_string(),
            ]
        );
    }

    #[test]
    fn a_build_reads_the_environment_of_the_process() {
        // PATH is set wherever tests run
        let found = std::env::var("PATH").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Opkgfile");
        fs::write(
            &path,
            opkgfile(
                "license = \"\\(read(\"env:PATH\").length)\"\noriginator = read?(\"env:OPS_NOT_SET\")\n",
            ),
        )
        .unwrap();
        let platform = Platform::new("linux".parse().unwrap(), "x8664".parse().unwrap()).unwrap();
        let build_time = BuildTime::from_unix_seconds(BUILT).unwrap();

        let spec = opkgfile::load(&path, &Options::new(platform, build_time)).unwrap();
        assert_eq!(spec.header.license, Some(found.chars().count().to_string()));
        assert_eq!(spec.header.originator, None);

        // and only what it is given, when it is given one
        let options = Options {
            platform,
            environment: BTreeMap::new(),
            build_time,
        };
        let loaded = opkgfile::load(&path, &options);
        assert!(matches!(loaded, Err(orbital::Error::Pkl(_))), "{loaded:?}");
    }
}
