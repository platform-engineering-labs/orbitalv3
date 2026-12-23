//! A repository's metadata against the rules in `Design.md`: what is added,
//! which channels a package is in, what pruning removes and what is read.
//!
//! The cases are the cross-implementation test vectors. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(feature = "repository")]

mod common;

use orbital::{
    Header, Id, Metadata as Extra, PackageName, Platform, Signature,
    repository::{Channel, Metadata},
};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};

/// When every package of the cases is built, unless it says otherwise.
const BUILT: &str = "20261221T093000Z";
/// An earlier build.
const EARLIER: &str = "20261220T093000Z";
const DIGEST: &str = "sha512:cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e";

/// One thing done to the metadata.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    /// `add`, `channel-add`, `channel-remove`, `yank` or `prune`.
    op: String,
    /// For `add`: the header as JSON, the `Signature` actions as JSON, the
    /// size of the archive, and the channels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    header: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signatures: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    channels: Option<Vec<String>>,
    /// For `channel-add`, `channel-remove` and `yank`: the package.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    /// For `channel-add` and `channel-remove`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    channel: Option<String>,
    /// For `prune`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    count: Option<u32>,
}

/// A package as it is read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Listed {
    id: String,
    channels: Vec<String>,
    size: u64,
    /// How many signatures it has.
    signatures: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// What each step gave. `add` gives `new` or `had`; `channel-add` gives
    /// `added` or `had`; the others give `removed` and then the ids of the
    /// packages they removed, each after a space. An error is its code.
    steps: Vec<String>,
    /// What reading gave: `ok`, or an error code.
    read: String,
    /// For `ok`: the packages, in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    entries: Option<Vec<Listed>>,
    /// The channels the metadata has at the end, in order.
    channels: Vec<String>,
    /// The packages that were yanked, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    yanked: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// Whose metadata it is: `publisher/reponame`.
    repository: String,
    platform: String,
    steps: Vec<Step>,
    /// The channels to read at the end.
    read: Vec<String>,
    expect: Outcome,
}

impl Step {
    fn run(&self, metadata: &mut Metadata) -> orbital::Result<String> {
        let id = || -> orbital::Result<Id> { self.id.as_deref().unwrap_or_default().parse() };
        let channel =
            || -> orbital::Result<Channel> { self.channel.as_deref().unwrap_or_default().parse() };
        let removed = |ids: Vec<Id>| {
            let mut text = "removed".to_string();
            for id in ids {
                text.push_str(&format!(" {id}"));
            }
            text
        };
        Ok(match self.op.as_str() {
            "add" => {
                let header =
                    Header::from_json(self.header.as_deref().unwrap_or_default().as_bytes())?;
                let mut signatures = Vec::new();
                for text in self.signatures.iter().flatten() {
                    signatures.push(Signature::from_json(text.as_bytes())?);
                }
                let mut channels = Vec::new();
                for text in self.channels.iter().flatten() {
                    channels.push(text.parse::<Channel>()?);
                }
                let size = self.size.unwrap_or_default();
                match metadata.add(&header, &signatures, size, &channels)? {
                    true => "new".to_string(),
                    false => "had".to_string(),
                }
            }
            "channel-add" => match metadata.add_to_channel(&id()?, &channel()?)? {
                true => "added".to_string(),
                false => "had".to_string(),
            },
            "channel-remove" => removed(metadata.remove_from_channel(&id()?, &channel()?)?.removed),
            "yank" => removed(metadata.yank(&id()?)?),
            "prune" => removed(metadata.prune(self.count.unwrap_or_default())?.removed),
            other => panic!("unknown step {other}"),
        })
    }
}

impl Case {
    fn run(&self) -> Outcome {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("metadata.db");
        let repository: PackageName = self.repository.parse().unwrap();
        let platform: Platform = self.platform.parse().unwrap();
        let mut metadata =
            Metadata::create(&path, &repository.publisher, &repository.name, platform).unwrap();
        let code = |error: orbital::Error| pelz::Code::code(&error).to_string();
        let steps = self
            .steps
            .iter()
            .map(|step| step.run(&mut metadata).unwrap_or_else(code))
            .collect();
        // what is read is what the file holds once it is closed
        drop(metadata);
        let metadata = Metadata::open_read_only(&path).unwrap();
        let read = || -> orbital::Result<Vec<Listed>> {
            let mut channels = Vec::new();
            for text in &self.read {
                channels.push(text.parse::<Channel>()?);
            }
            Ok(metadata
                .entries(&channels)?
                .into_iter()
                .map(|entry| Listed {
                    id: entry.header.id().unwrap().to_string(),
                    channels: entry.channels.iter().map(ToString::to_string).collect(),
                    size: entry.size,
                    signatures: entry.signatures.len(),
                })
                .collect())
        };
        let (read, entries) = match read() {
            Ok(entries) => ("ok".to_string(), Some(entries)),
            Err(error) => (code(error), None),
        };
        Outcome {
            steps,
            read,
            entries,
            channels: metadata
                .channels()
                .unwrap()
                .iter()
                .map(ToString::to_string)
                .collect(),
            yanked: metadata
                .yanked()
                .unwrap()
                .iter()
                .map(ToString::to_string)
                .collect(),
        }
    }
}

// --- writing a case ---

/// An id written short: `app@1.0.0` is that release of `a.example/app`, built
/// at `BUILT`. One with a publisher or a build time is itself.
fn id(short: &str) -> String {
    let (name, version) = short.split_once('@').expect("name@version");
    let name = match name.contains('/') {
        true => name.to_string(),
        false => format!("a.example/{name}"),
    };
    match version.contains('_') {
        true => format!("{name}@{version}"),
        false => format!("{name}@{version}_{BUILT}"),
    }
}

/// The header of the package `short` for `platform`, with a summary.
fn header_of(short: &str, platform: &str, summary: &str) -> String {
    let id: Id = id(short).parse().unwrap();
    let platform: Platform = platform.parse().unwrap();
    let header = Header {
        name: id.name().name.clone(),
        version: id.version().clone(),
        publisher: id.name().publisher.clone(),
        originator: None,
        license: None,
        arch: platform.arch(),
        os: platform.os(),
        summary: summary.to_string(),
        description: String::new(),
        requirements: Vec::new(),
        metadata: Extra::new(),
    };
    header.to_json().unwrap()
}

/// A signature action that is well formed and signs nothing.
fn signature(key: char) -> String {
    let part = format!(r#"{{"digest":"{DIGEST}","sig":"AAAA"}}"#);
    format!(
        r#"{{"type":"Signature","v":1,"alg":"ed25519","key_id":"{}","signed_at":"2026-12-21T09:30:00Z","header":{part},"manifest":{part}}}"#,
        key.to_string().repeat(64),
    )
}

fn strings(texts: &[&str]) -> Vec<String> {
    texts.iter().map(ToString::to_string).collect()
}

/// Add a header, with one signature and a size of 100.
fn add_header(header: String, channels: &[&str]) -> Step {
    Step {
        op: "add".to_string(),
        header: Some(header),
        signatures: Some(vec![signature('a')]),
        size: Some(100),
        channels: Some(strings(channels)),
        ..Step::default()
    }
}

/// Add the package `short`, for `linux-arm64`.
fn add(short: &str, channels: &[&str]) -> Step {
    add_header(header_of(short, "linux-arm64", ""), channels)
}

fn channel_add(short: &str, channel: &str) -> Step {
    Step {
        op: "channel-add".to_string(),
        id: Some(id(short)),
        channel: Some(channel.to_string()),
        ..Step::default()
    }
}

fn channel_remove(short: &str, channel: &str) -> Step {
    Step {
        op: "channel-remove".to_string(),
        ..channel_add(short, channel)
    }
}

fn yank(short: &str) -> Step {
    Step {
        op: "yank".to_string(),
        id: Some(id(short)),
        ..Step::default()
    }
}

fn prune(count: u32) -> Step {
    Step {
        op: "prune".to_string(),
        count: Some(count),
        ..Step::default()
    }
}

/// A package as it is read, with one signature and a size of 100.
fn listed(short: &str, channels: &[&str]) -> Listed {
    Listed {
        id: id(short),
        channels: strings(channels),
        size: 100,
        signatures: 1,
    }
}

/// What a step gives when it removes the packages written short.
fn removed(shorts: &[&str]) -> String {
    let mut text = "removed".to_string();
    for short in shorts {
        text.push_str(&format!(" {}", id(short)));
    }
    text
}

/// A case on the metadata of `a.example/main` for `linux-arm64`.
fn case(
    name: &str,
    steps: Vec<Step>,
    read: &[&str],
    gave: &[&str],
    entries: Vec<Listed>,
    channels: &[&str],
) -> Case {
    Case {
        name: name.to_string(),
        repository: "a.example/main".to_string(),
        platform: "linux-arm64".to_string(),
        steps,
        read: strings(read),
        expect: Outcome {
            steps: strings(gave),
            read: "ok".to_string(),
            entries: Some(entries),
            channels: strings(channels),
            yanked: Vec::new(),
        },
    }
}

/// A case that ends with the packages written short yanked.
fn yanking(mut case: Case, shorts: &[&str]) -> Case {
    case.expect.yanked = shorts.iter().map(|short| id(short)).collect();
    case
}

/// A case whose reading fails.
fn unread(name: &str, steps: Vec<Step>, read: &[&str], gave: &[&str], code: &str) -> Case {
    let mut case = case(name, steps, read, gave, Vec::new(), &["stable"]);
    case.expect.read = code.to_string();
    case.expect.entries = None;
    case
}

fn cases() -> Vec<Case> {
    let earlier = format!("app@1.0.0_{EARLIER}");
    let earlier = earlier.as_str();
    vec![
        // --- adding, and what is read ---
        case(
            "a-package-is-added",
            vec![add("app@1.0.0", &["stable"])],
            &["stable"],
            &["new"],
            vec![listed("app@1.0.0", &["stable"])],
            &["stable"],
        ),
        case(
            "a-package-in-two-channels",
            vec![add("app@1.0.0", &["stable", "dev"])],
            &["dev"],
            &["new"],
            vec![listed("app@1.0.0", &["dev", "stable"])],
            &["dev", "stable"],
        ),
        case(
            "what-is-read-is-in-any-of-the-channels",
            vec![
                add("app@1.0.0", &["stable"]),
                add("app@2.0.0", &["dev"]),
                add("lib@1.0.0", &["beta"]),
            ],
            &["stable", "dev"],
            &["new", "new", "new"],
            vec![
                listed("app@1.0.0", &["stable"]),
                listed("app@2.0.0", &["dev"]),
            ],
            &["beta", "dev", "stable"],
        ),
        case(
            "read-in-order-of-name-and-then-version",
            vec![
                add("b@1.0.0", &["stable"]),
                add("app@10.0.0", &["stable"]),
                add("app@1.0.0", &["stable"]),
                add("app@9.0.0", &["stable"]),
                add(earlier, &["stable"]),
            ],
            &["stable"],
            &["new", "new", "new", "new", "new"],
            vec![
                listed(earlier, &["stable"]),
                listed("app@1.0.0", &["stable"]),
                listed("app@9.0.0", &["stable"]),
                listed("app@10.0.0", &["stable"]),
                listed("b@1.0.0", &["stable"]),
            ],
            &["stable"],
        ),
        case(
            "a-channel-that-is-not-there-has-nothing",
            vec![add("app@1.0.0", &["stable"])],
            &["nightly"],
            &["new"],
            vec![],
            &["stable"],
        ),
        unread(
            "reading-without-a-channel",
            vec![add("app@1.0.0", &["stable"])],
            &[],
            &["new"],
            "invalid-channel",
        ),
        unread(
            "reading-a-channel-with-a-bad-name",
            vec![add("app@1.0.0", &["stable"])],
            &["Stable"],
            &["new"],
            "invalid-channel",
        ),
        // --- adding what is there ---
        case(
            "adding-the-same-package-again",
            vec![add("app@1.0.0", &["stable"]), add("app@1.0.0", &["stable"])],
            &["stable"],
            &["new", "had"],
            vec![listed("app@1.0.0", &["stable"])],
            &["stable"],
        ),
        case(
            "adding-the-same-package-to-another-channel",
            vec![
                add("app@1.0.0", &["stable"]),
                // the size and the signatures it was first added with stay
                Step {
                    size: Some(999),
                    signatures: Some(vec![signature('b'), signature('c')]),
                    ..add("app@1.0.0", &["dev"])
                },
            ],
            &["stable"],
            &["new", "had"],
            vec![listed("app@1.0.0", &["dev", "stable"])],
            &["dev", "stable"],
        ),
        case(
            "another-package-under-a-name-and-version",
            vec![
                add("app@1.0.0", &["stable"]),
                add_header(
                    header_of("app@1.0.0", "linux-arm64", "not the same"),
                    &["dev"],
                ),
            ],
            &["stable"],
            &["new", "conflict"],
            vec![listed("app@1.0.0", &["stable"])],
            &["stable"],
        ),
        case(
            "an-older-version-is-not-refused",
            vec![add("app@2.0.0", &["stable"]), add("app@1.0.0", &["stable"])],
            &["stable"],
            &["new", "new"],
            vec![
                listed("app@1.0.0", &["stable"]),
                listed("app@2.0.0", &["stable"]),
            ],
            &["stable"],
        ),
        // --- what cannot be added ---
        case(
            "a-package-of-another-publisher",
            vec![add("b.example/app@1.0.0", &["stable"])],
            &["stable"],
            &["not-of-repository"],
            vec![],
            &[],
        ),
        case(
            "a-package-for-another-platform",
            vec![add_header(
                header_of("app@1.0.0", "all-all", ""),
                &["stable"],
            )],
            &["stable"],
            &["not-of-repository"],
            vec![],
            &[],
        ),
        case(
            "a-package-that-is-not-signed",
            vec![Step {
                signatures: Some(vec![]),
                ..add("app@1.0.0", &["stable"])
            }],
            &["stable"],
            &["no-signature"],
            vec![],
            &[],
        ),
        case(
            "a-package-added-to-no-channel",
            vec![add("app@1.0.0", &[])],
            &["stable"],
            &["invalid-channel"],
            vec![],
            &[],
        ),
        case(
            "a-package-added-to-a-channel-with-a-bad-name",
            vec![add("app@1.0.0", &["stable", "dev-"])],
            &["stable"],
            &["invalid-channel"],
            vec![],
            &[],
        ),
        // --- putting in a channel and taking from one ---
        case(
            "a-package-is-put-in-a-channel",
            vec![
                add("app@1.0.0", &["dev"]),
                channel_add("app@1.0.0", "stable"),
                channel_add("app@1.0.0", "stable"),
            ],
            &["stable"],
            &["new", "added", "had"],
            vec![listed("app@1.0.0", &["dev", "stable"])],
            &["dev", "stable"],
        ),
        case(
            "putting-a-package-that-is-not-there-in-a-channel",
            vec![
                add("app@1.0.0", &["dev"]),
                channel_add("app@2.0.0", "stable"),
                channel_add("b.example/app@1.0.0", "stable"),
            ],
            &["dev", "stable"],
            &["new", "no-such-package", "no-such-package"],
            vec![listed("app@1.0.0", &["dev"])],
            &["dev"],
        ),
        case(
            "a-package-is-taken-from-one-of-its-channels",
            vec![
                add("app@1.0.0", &["dev", "stable"]),
                channel_remove("app@1.0.0", "dev"),
            ],
            &["dev", "stable"],
            &["new", "removed"],
            vec![listed("app@1.0.0", &["stable"])],
            &["stable"],
        ),
        case(
            "a-package-taken-from-its-last-channel-is-removed",
            vec![
                add("app@1.0.0", &["dev"]),
                add("app@2.0.0", &["stable"]),
                channel_remove("app@1.0.0", "dev"),
            ],
            &["dev", "stable"],
            &["new", "new", &removed(&["app@1.0.0"])],
            vec![listed("app@2.0.0", &["stable"])],
            &["stable"],
        ),
        case(
            "a-package-taken-from-a-channel-it-is-not-in",
            vec![
                add("app@1.0.0", &["dev"]),
                channel_remove("app@1.0.0", "stable"),
            ],
            &["dev"],
            &["new", "removed"],
            vec![listed("app@1.0.0", &["dev"])],
            &["dev"],
        ),
        case(
            "taking-a-package-that-is-not-there-from-a-channel",
            vec![
                add("app@1.0.0", &["dev"]),
                channel_remove("app@2.0.0", "dev"),
            ],
            &["dev"],
            &["new", "no-such-package"],
            vec![listed("app@1.0.0", &["dev"])],
            &["dev"],
        ),
        // --- yanking ---
        yanking(
            case(
                "a-package-is-yanked",
                vec![
                    add("app@1.0.0", &["dev", "stable"]),
                    add("app@2.0.0", &["stable"]),
                    yank("app@1.0.0"),
                ],
                &["dev", "stable"],
                &["new", "new", &removed(&["app@1.0.0"])],
                vec![listed("app@2.0.0", &["stable"])],
                &["stable"],
            ),
            &["app@1.0.0"],
        ),
        case(
            "yanking-a-package-that-is-not-there",
            vec![add("app@1.0.0", &["stable"]), yank("lib@1.0.0")],
            &["stable"],
            &["new", "no-such-package"],
            vec![listed("app@1.0.0", &["stable"])],
            &["stable"],
        ),
        yanking(
            case(
                "yanking-a-package-twice",
                vec![
                    add("app@1.0.0", &["stable"]),
                    yank("app@1.0.0"),
                    yank("app@1.0.0"),
                ],
                &["stable"],
                &["new", &removed(&["app@1.0.0"]), "no-such-package"],
                vec![],
                &[],
            ),
            &["app@1.0.0"],
        ),
        yanking(
            case(
                "a-yanked-package-is-not-published-again",
                vec![
                    add("app@1.0.0", &["stable"]),
                    yank("app@1.0.0"),
                    // not with the header it had, and not with another
                    add("app@1.0.0", &["stable"]),
                    add_header(
                        header_of("app@1.0.0", "linux-arm64", "not the same"),
                        &["dev"],
                    ),
                    // another build of the release is another package
                    add(earlier, &["stable"]),
                ],
                &["stable"],
                &["new", &removed(&["app@1.0.0"]), "yanked", "yanked", "new"],
                vec![listed(earlier, &["stable"])],
                &["stable"],
            ),
            &["app@1.0.0"],
        ),
        yanking(
            case(
                "what-was-yanked-is-read-in-order",
                vec![
                    add("lib@1.0.0", &["stable"]),
                    add("app@10.0.0", &["stable"]),
                    add("app@9.0.0", &["dev"]),
                    yank("lib@1.0.0"),
                    yank("app@10.0.0"),
                    yank("app@9.0.0"),
                ],
                &["stable"],
                &[
                    "new",
                    "new",
                    "new",
                    &removed(&["lib@1.0.0"]),
                    &removed(&["app@10.0.0"]),
                    &removed(&["app@9.0.0"]),
                ],
                vec![],
                &[],
            ),
            &["app@9.0.0", "app@10.0.0", "lib@1.0.0"],
        ),
        case(
            "a-package-removed-another-way-is-published-again",
            vec![
                add("app@1.0.0", &["stable"]),
                channel_remove("app@1.0.0", "stable"),
                add("app@1.0.0", &["stable"]),
                add("app@2.0.0", &["stable"]),
                prune(1),
                add("app@1.0.0", &["dev"]),
            ],
            &["dev", "stable"],
            &[
                "new",
                &removed(&["app@1.0.0"]),
                "new",
                "new",
                &removed(&["app@1.0.0"]),
                "new",
            ],
            vec![
                listed("app@1.0.0", &["dev"]),
                listed("app@2.0.0", &["stable"]),
            ],
            &["dev", "stable"],
        ),
        // --- pruning ---
        case(
            "pruning-keeps-the-newest",
            vec![
                add("app@1.0.0", &["stable"]),
                add("app@3.0.0", &["stable"]),
                add("app@2.0.0", &["stable"]),
                prune(2),
            ],
            &["stable"],
            &["new", "new", "new", &removed(&["app@1.0.0"])],
            vec![
                listed("app@2.0.0", &["stable"]),
                listed("app@3.0.0", &["stable"]),
            ],
            &["stable"],
        ),
        case(
            "pruning-is-by-channel",
            vec![
                add("app@1.0.0", &["stable"]),
                add("app@2.0.0", &["dev"]),
                add("app@3.0.0", &["dev"]),
                add("app@4.0.0", &["dev"]),
                prune(1),
            ],
            &["dev", "stable"],
            &[
                "new",
                "new",
                "new",
                "new",
                &removed(&["app@2.0.0", "app@3.0.0"]),
            ],
            vec![
                listed("app@1.0.0", &["stable"]),
                listed("app@4.0.0", &["dev"]),
            ],
            &["dev", "stable"],
        ),
        case(
            "a-package-pruned-from-one-channel-stays-in-another",
            vec![
                add("app@1.0.0", &["dev", "stable"]),
                add("app@2.0.0", &["dev"]),
                add("app@3.0.0", &["dev"]),
                prune(1),
            ],
            &["dev", "stable"],
            &["new", "new", "new", &removed(&["app@2.0.0"])],
            vec![
                listed("app@1.0.0", &["stable"]),
                listed("app@3.0.0", &["dev"]),
            ],
            &["dev", "stable"],
        ),
        case(
            "pruning-is-by-name",
            vec![
                add("lib@1.0.0", &["stable"]),
                add("lib@2.0.0", &["stable"]),
                add("app@1.0.0", &["stable"]),
                add("app@2.0.0", &["stable"]),
                prune(1),
            ],
            &["stable"],
            &[
                "new",
                "new",
                "new",
                "new",
                &removed(&["app@1.0.0", "lib@1.0.0"]),
            ],
            vec![
                listed("app@2.0.0", &["stable"]),
                listed("lib@2.0.0", &["stable"]),
            ],
            &["stable"],
        ),
        case(
            "pruning-counts-builds",
            vec![
                add("app@1.0.0", &["stable"]),
                add(earlier, &["stable"]),
                prune(1),
            ],
            &["stable"],
            &["new", "new", &removed(&[earlier])],
            vec![listed("app@1.0.0", &["stable"])],
            &["stable"],
        ),
        case(
            "pruning-orders-versions-and-not-their-text",
            vec![
                add("app@10.0.0", &["stable"]),
                add("app@9.0.0", &["stable"]),
                prune(1),
            ],
            &["stable"],
            &["new", "new", &removed(&["app@9.0.0"])],
            vec![listed("app@10.0.0", &["stable"])],
            &["stable"],
        ),
        case(
            "pruning-to-none-keeps-everything",
            vec![
                add("app@1.0.0", &["stable"]),
                add("app@2.0.0", &["stable"]),
                prune(0),
            ],
            &["stable"],
            &["new", "new", "removed"],
            vec![
                listed("app@1.0.0", &["stable"]),
                listed("app@2.0.0", &["stable"]),
            ],
            &["stable"],
        ),
        case(
            "pruning-to-more-than-there-are",
            vec![add("app@1.0.0", &["stable"]), prune(5)],
            &["stable"],
            &["new", "removed"],
            vec![listed("app@1.0.0", &["stable"])],
            &["stable"],
        ),
        case(
            "an-older-version-is-added-and-then-pruned",
            vec![
                add("app@2.0.0", &["stable"]),
                add("app@1.0.0", &["stable"]),
                prune(1),
            ],
            &["stable"],
            &["new", "new", &removed(&["app@1.0.0"])],
            vec![listed("app@2.0.0", &["stable"])],
            &["stable"],
        ),
    ]
}

vector_tests!("testdata/vectors/metadata.json", Layout::Pretty);

/// Metadata files that each implementation wrote, which both read. The Rust
/// one is written here, and the Go one by orbital-go's tests:
///
///     cargo test --test metadata -- --ignored regenerate_metadata_file
mod files {
    use super::*;

    const DIR: &str = "testdata/vectors/metadata-files";

    /// What both files hold, done to new metadata of `a.example/main` for
    /// `linux-arm64`.
    fn steps() -> Vec<Step> {
        vec![
            add("app@1.0.0", &["stable", "dev"]),
            add("app@2.0.0", &["dev"]),
            add("lib@1.0.0", &["stable"]),
            add("lib@0.9.0", &["stable"]),
            yank("lib@0.9.0"),
        ]
    }

    #[test]
    #[ignore = "rewrites the metadata file"]
    fn regenerate_metadata_file() {
        let path = std::path::Path::new(DIR).join("rust.db");
        let _ = std::fs::remove_file(&path);
        let whose: PackageName = "a.example/main".parse().unwrap();
        let linux: Platform = "linux-arm64".parse().unwrap();
        let mut metadata = Metadata::create(&path, &whose.publisher, &whose.name, linux).unwrap();
        for step in steps() {
            step.run(&mut metadata).unwrap();
        }
    }

    #[test]
    fn files_written_by_each_implementation_are_read() {
        for file in ["rust.db", "go.db"] {
            let path = std::path::Path::new(DIR).join(file);
            let metadata =
                Metadata::open_read_only(&path).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert_eq!(metadata.publisher().to_string(), "a.example", "{file}");
            assert_eq!(metadata.name().to_string(), "main", "{file}");
            assert_eq!(metadata.platform().to_string(), "linux-arm64", "{file}");
            metadata.check().unwrap();
            let read = |channels: &[&str]| -> Vec<String> {
                let channels: Vec<Channel> = channels.iter().map(|c| c.parse().unwrap()).collect();
                let entries = metadata.entries(&channels).unwrap();
                entries
                    .iter()
                    .map(|entry| {
                        let held: Vec<&str> = entry.channels.iter().map(Channel::as_str).collect();
                        assert_eq!((entry.size, entry.signatures.len()), (100, 1), "{file}");
                        format!("{} {}", entry.header.id().unwrap(), held.join(","))
                    })
                    .collect()
            };
            assert_eq!(
                read(&["stable"]),
                [
                    format!("{} dev,stable", id("app@1.0.0")),
                    format!("{} stable", id("lib@1.0.0"))
                ],
                "{file}"
            );
            assert_eq!(read(&["dev", "stable"]).len(), 3, "{file}");
            let yanked: Vec<String> = metadata
                .yanked()
                .unwrap()
                .iter()
                .map(ToString::to_string)
                .collect();
            assert_eq!(yanked, [id("lib@0.9.0")], "{file}");
            // nothing is written beside a file that is read
            let beside = std::fs::read_dir(DIR).unwrap().count();
            assert_eq!(beside, 2, "{file}");
        }
    }
}
