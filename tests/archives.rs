//! The `.opkg` archive against the rules in `Design.md`: what is read, what is
//! refused, and that what is built is read back.
//!
//! The format cases are the cross-implementation test vectors. Their archives
//! are put together byte by byte, with compressed data that is written out
//! here and not made by a compressor, so the vectors do not change when a
//! compressor does. After changing the cases, regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(feature = "archive")]

mod common;

use orbital::opki::Digest;
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The header every case starts from, in the one form it is written in.
const HEADER: &str = concat!(
    r#"{"v":1,"name":"formae","version":"1.2.3_20261221T093000Z","publisher":"platform.engineering","#,
    r#""arch":"arm64","os":"darwin","summary":"Infrastructure as code","description":"","#,
    r#""requirements":[],"metadata":{}}"#
);

/// A manifest: `HEADER` with these actions, as JSON text.
fn manifest_with(actions: &[String]) -> String {
    format!(
        "{},\"actions\":[{}]}}",
        HEADER.strip_suffix('}').unwrap(),
        actions.join(",")
    )
}

fn dir(path: &str) -> String {
    format!(r#"{{"type":"Dir","path":"{path}","owner":"root","group":"admin","mode":"0755"}}"#)
}

fn link(path: &str) -> String {
    format!(
        r#"{{"type":"SymLink","path":"{path}","owner":"root","group":"admin","target":"../lib/x"}}"#
    )
}

/// A template called `name`, written to `path` from the file at `source`.
fn template(path: &str, name: &str, source: &str) -> String {
    format!(
        r#"{{"type":"Template","path":"{path}","owner":"root","group":"admin","mode":"0644","name":"{name}","source":"{source}"}}"#
    )
}

/// A file action that says its contents are `contents`, at `offset` in the
/// payload and taking `csize` bytes there.
fn file(path: &str, contents: &[u8], offset: u64, csize: u64) -> String {
    file_stating(path, &Digest::of(contents), offset, csize, contents.len())
}

fn file_stating(path: &str, digest: &Digest, offset: u64, csize: u64, size: usize) -> String {
    format!(
        r#"{{"type":"File","path":"{path}","owner":"root","group":"admin","mode":"0644","digest":"{digest}","offset":{offset},"csize":{csize},"size":{size}}}"#
    )
}

/// A signature action that is well formed and signs nothing. Opening an
/// archive verifies no signature.
fn signature(key: char) -> String {
    let digest = Digest::of(&[]);
    let part = format!(r#"{{"digest":"{digest}","sig":"AAAA"}}"#);
    format!(
        r#"{{"type":"Signature","v":1,"alg":"ed25519","key_id":"{}","signed_at":"2026-12-21T09:30:00Z","header":{part},"manifest":{part}}}"#,
        key.to_string().repeat(64),
    )
}

/// `data` as one Zstandard frame that compresses nothing: the frame's header
/// with the content size, and one raw block. For up to 65791 bytes.
fn frame(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x28, 0xb5, 0x2f, 0xfd];
    match data.len() {
        // a single segment, with the content size in one byte
        size @ 0..=255 => out.extend([0x20, size as u8]),
        // a single segment, with the content size less 256 in two bytes
        size @ 256..=65791 => {
            out.push(0x60);
            out.extend(((size - 256) as u16).to_le_bytes());
        }
        size => panic!("{size} bytes is more than a case needs"),
    }
    // the block header: the last block, raw, and its size
    let block = ((data.len() as u32) << 3) | 1;
    out.extend(&block.to_le_bytes()[..3]);
    out.extend(data);
    out
}

/// `"orbital\n"` 64 times over, 512 bytes, as `zstd -19` compresses it.
const COMPRESSED: [u8; 24] = [
    0x28, 0xb5, 0x2f, 0xfd, 0x00, 0x68, 0x7d, 0x00, 0x00, 0x40, 0x6f, 0x72, 0x62, 0x69, 0x74, 0x61,
    0x6c, 0x0a, 0x01, 0x00, 0xf5, 0xd5, 0xcb, 0x05,
];

/// The preamble of an archive whose manifest takes `stored` bytes and is
/// `size` bytes as JSON.
fn preamble(stored: u32, size: u32) -> Vec<u8> {
    let mut out = b"OPKG".to_vec();
    out.extend([1, 1, 0, 0]);
    out.extend(stored.to_le_bytes());
    out.extend(size.to_le_bytes());
    out
}

/// An archive of `manifest` and `payload`, as they are given.
fn archive(manifest: &str, payload: &[u8]) -> Vec<u8> {
    let packed = frame(manifest.as_bytes());
    let mut out = preamble(packed.len() as u32, manifest.len() as u32);
    out.extend(packed);
    out.extend(payload);
    out
}

/// A well-formed archive of `files`, each with its contents in a frame of
/// its own, and `others`, actions that are not files. Returns the manifest
/// as well.
fn package(files: &[(&str, &[u8])], others: &[String]) -> (String, Vec<u8>) {
    let mut files = files.to_vec();
    files.sort();
    let mut actions: Vec<(String, String)> = Vec::new();
    let mut payload = Vec::new();
    for (path, contents) in files {
        let packed = if contents.is_empty() {
            Vec::new()
        } else {
            frame(contents)
        };
        actions.push((
            path.to_string(),
            file(path, contents, payload.len() as u64, packed.len() as u64),
        ));
        payload.extend(packed);
    }
    let mut signatures = Vec::new();
    for other in others {
        match other.split_once(r#""path":""#) {
            Some((_, rest)) => {
                actions.push((rest.split('"').next().unwrap().to_string(), other.clone()))
            }
            None => signatures.push(other.clone()),
        }
    }
    actions.sort();
    signatures.sort();
    let actions: Vec<String> = actions
        .into_iter()
        .map(|(_, action)| action)
        .chain(signatures)
        .collect();
    let manifest = manifest_with(&actions);
    let bytes = archive(&manifest, &payload);
    (manifest, bytes)
}

mod format {
    use super::*;
    use orbital::{Action, archive::Archive};
    use std::io::Cursor;

    /// What opening an archive and reading every file gives.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct Outcome {
        /// `ok`, or an error code.
        result: String,
        /// For `ok`: the manifest, as JSON text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        manifest: Option<String>,
        /// For `ok`: the contents of each file by path, as hex.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        files: Option<BTreeMap<String, String>>,
    }

    impl Outcome {
        fn ok(manifest: &str, files: &[(&str, &[u8])]) -> Outcome {
            Outcome {
                result: "ok".to_string(),
                manifest: Some(manifest.to_string()),
                files: Some(
                    files
                        .iter()
                        .map(|(path, contents)| (path.to_string(), pelz::hex::encode(contents)))
                        .collect(),
                ),
            }
        }

        fn err(code: &str) -> Outcome {
            Outcome {
                result: code.to_string(),
                manifest: None,
                files: None,
            }
        }
    }

    /// Opening `archive` and reading every file in it.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct Case {
        name: String,
        /// The archive's bytes, as hex.
        archive: String,
        expect: Outcome,
    }

    impl Case {
        fn run(&self) -> Outcome {
            let bytes = pelz::hex::decode(&self.archive).unwrap();
            let read = || -> orbital::Result<Outcome> {
                let mut archive = Archive::open(Cursor::new(&bytes))?;
                let manifest = archive.manifest().clone();
                let mut files = BTreeMap::new();
                for action in manifest.contents() {
                    if let Action::File(file) = action {
                        let mut contents = Vec::new();
                        archive.read_file(&file.path, &mut contents)?;
                        files.insert(file.path.to_string(), pelz::hex::encode(contents));
                    }
                }
                // checking the contents agrees with reading them
                archive.check_contents()?;
                Ok(Outcome {
                    result: "ok".to_string(),
                    manifest: Some(manifest.to_json()),
                    files: Some(files),
                })
            };
            read().unwrap_or_else(|err| Outcome::err(pelz::Code::code(&err)))
        }
    }

    fn cases() -> Vec<Case> {
        let mut out = Vec::new();
        let mut case = |name: &str, archive: Vec<u8>, expect: Outcome| {
            out.push(Case {
                name: name.to_string(),
                archive: pelz::hex::encode(archive),
                expect,
            });
        };
        let ops: &[u8] = b"#!/bin/sh\necho ops\n";
        let readme: &[u8] = b"Orbital\n";

        // --- what is read ---

        let files: &[(&str, &[u8])] = &[("bin/ops", ops)];
        let (manifest, bytes) = package(files, &[]);
        case("one-file", bytes, Outcome::ok(&manifest, files));

        let files: &[(&str, &[u8])] = &[("share/README", readme), ("bin/ops", ops)];
        let (manifest, bytes) = package(
            files,
            &[dir("bin"), dir("share"), link("bin/orbital"), dir("var")],
        );
        case(
            "files-directories-and-a-symlink",
            bytes,
            Outcome::ok(&manifest, files),
        );

        let (manifest, bytes) = package(&[], &[dir("var"), link("current")]);
        case("no-files", bytes, Outcome::ok(&manifest, &[]));

        // a template has nothing in the payload: the file it is made from has
        let files: &[(&str, &[u8])] = &[
            ("bin/ops", ops),
            ("share/ops.conf.otpl", b"port = <%= cfg.ops.port %>\n"),
        ];
        let (manifest, bytes) = package(
            files,
            &[
                dir("etc"),
                template("etc/ops.conf", "ops.conf", "share/ops.conf.otpl"),
            ],
        );
        case("a-template", bytes, Outcome::ok(&manifest, files));

        // an archive is not opened with a manifest that breaks a template's rules
        let (manifest, bytes) = package(
            &[("bin/ops", ops)],
            &[template("etc/ops.conf", "ops.conf", "share/ops.conf.otpl")],
        );
        assert!(manifest.contains(r#""type":"Template""#));
        case(
            "a-template-of-no-file",
            bytes,
            Outcome::err("invalid-manifest"),
        );

        let (manifest, bytes) = package(&[], &[]);
        case("no-actions", bytes, Outcome::ok(&manifest, &[]));

        // an empty file takes nothing in the payload, wherever it comes
        let files: &[(&str, &[u8])] = &[("a", b""), ("b", ops), ("c", b""), ("d", readme)];
        let (manifest, bytes) = package(files, &[]);
        case("empty-files", bytes, Outcome::ok(&manifest, files));

        let files: &[(&str, &[u8])] = &[("only", b"")];
        let (manifest, bytes) = package(files, &[]);
        case("only-an-empty-file", bytes, Outcome::ok(&manifest, files));

        let files: &[(&str, &[u8])] = &[("bin/ops", ops)];
        let (manifest, bytes) = package(files, &[signature('b'), signature('a')]);
        case("signed", bytes, Outcome::ok(&manifest, files));

        // contents as a real compressor writes them
        let repeated = b"orbital\n".repeat(64);
        let manifest = manifest_with(&[file("data", &repeated, 0, COMPRESSED.len() as u64)]);
        case(
            "compressed-contents",
            archive(&manifest, &COMPRESSED),
            Outcome::ok(&manifest, &[("data", &repeated)]),
        );

        // contents may be more than one frame
        let two = [frame(b"#!/bin/sh\n"), frame(b"echo ops\n")].concat();
        let manifest = manifest_with(&[file("bin/ops", ops, 0, two.len() as u64)]);
        case(
            "contents-in-two-frames",
            archive(&manifest, &two),
            Outcome::ok(&manifest, &[("bin/ops", ops)]),
        );

        // a manifest of fewer than 256 bytes does not exist, so every case
        // above has the two-byte content size; this one has a large manifest
        let many: Vec<String> = (0..300).map(|n| dir(&format!("d{n:03}"))).collect();
        let manifest = manifest_with(&many);
        case(
            "many-actions",
            archive(&manifest, &[]),
            Outcome::ok(&manifest, &[]),
        );

        // --- the preamble ---

        let (manifest, good) = package(&[("bin/ops", ops)], &[]);
        let packed = frame(manifest.as_bytes());
        let payload = frame(ops);
        let with_preamble =
            |preamble: Vec<u8>| [preamble, packed.clone(), payload.clone()].concat();
        let (stored, size) = (packed.len() as u32, manifest.len() as u32);

        case("empty", Vec::new(), Outcome::err("invalid-archive"));
        case(
            "shorter-than-the-preamble",
            good[..15].to_vec(),
            Outcome::err("invalid-archive"),
        );
        case(
            "only-a-preamble",
            good[..16].to_vec(),
            Outcome::err("invalid-archive"),
        );
        let mut bytes = good.clone();
        bytes[..4].copy_from_slice(b"opkg");
        case("magic-in-lowercase", bytes, Outcome::err("invalid-archive"));
        // what the format before this one starts with
        let mut bytes = b"opkg79".to_vec();
        bytes.extend([0, 0]);
        bytes.extend(stored.to_le_bytes());
        bytes.extend(&packed);
        bytes.extend(&payload);
        case("the-earlier-format", bytes, Outcome::err("invalid-archive"));
        for (name, version) in [("version-0", 0u8), ("version-2", 2), ("version-255", 255)] {
            let mut bytes = good.clone();
            bytes[4] = version;
            case(name, bytes, Outcome::err("unsupported-version"));
        }
        for (name, compression) in [("compression-0", 0u8), ("compression-2", 2)] {
            let mut bytes = good.clone();
            bytes[5] = compression;
            case(name, bytes, Outcome::err("unsupported-compression"));
        }
        for (name, at) in [("reserved-byte-6", 6), ("reserved-byte-7", 7)] {
            let mut bytes = good.clone();
            bytes[at] = 1;
            case(name, bytes, Outcome::err("invalid-archive"));
        }
        // a version this implementation does not know is said before anything
        // else about the file is judged
        let mut bytes = good.clone();
        bytes[4] = 2;
        bytes[5] = 9;
        bytes[6] = 9;
        case(
            "version-2-with-everything-else-unknown",
            bytes,
            Outcome::err("unsupported-version"),
        );

        // --- the manifest ---

        case(
            "manifest-runs-past-the-end",
            with_preamble(preamble(stored + payload.len() as u32 + 1, size)),
            Outcome::err("invalid-archive"),
        );
        case(
            "manifest-length-of-zero",
            with_preamble(preamble(0, size)),
            Outcome::err("invalid-archive"),
        );
        case(
            "manifest-length-one-short",
            with_preamble(preamble(stored - 1, size)),
            Outcome::err("invalid-archive"),
        );
        case(
            "manifest-length-one-long",
            with_preamble(preamble(stored + 1, size)),
            Outcome::err("invalid-archive"),
        );
        case(
            "manifest-size-one-short",
            with_preamble(preamble(stored, size - 1)),
            Outcome::err("invalid-archive"),
        );
        case(
            "manifest-size-one-long",
            with_preamble(preamble(stored, size + 1)),
            Outcome::err("invalid-archive"),
        );
        case(
            "manifest-size-over-the-limit",
            with_preamble(preamble(stored, (64 << 20) + 1)),
            Outcome::err("invalid-archive"),
        );
        let mut bytes = preamble(manifest.len() as u32, manifest.len() as u32);
        bytes.extend(manifest.as_bytes());
        bytes.extend(&payload);
        case(
            "manifest-not-compressed",
            bytes,
            Outcome::err("invalid-archive"),
        );
        let mut bytes = good.clone();
        bytes[16] ^= 0xff;
        case(
            "manifest-frame-damaged",
            bytes,
            Outcome::err("invalid-archive"),
        );

        let spaced = manifest.replacen(r#"{"v":1,"#, r#"{"v": 1,"#, 1);
        case(
            "manifest-with-whitespace",
            archive(&spaced, &payload),
            Outcome::err("invalid-archive"),
        );
        let unordered = manifest_with(&[file("bin/ops", ops, 0, payload.len() as u64), dir("bin")]);
        case(
            "manifest-actions-out-of-order",
            archive(&unordered, &payload),
            Outcome::err("invalid-archive"),
        );
        case(
            "manifest-not-json",
            archive("not a manifest", &[]),
            Outcome::err("invalid-json"),
        );
        case(
            "manifest-empty",
            archive("", &[]),
            Outcome::err("invalid-json"),
        );
        case(
            "manifest-of-a-later-version",
            archive(&manifest.replacen(r#""v":1"#, r#""v":2"#, 1), &payload),
            Outcome::err("unsupported-version"),
        );
        case(
            "manifest-with-a-path-twice",
            archive(&manifest_with(&[dir("bin"), dir("bin")]), &[]),
            Outcome::err("invalid-manifest"),
        );
        case(
            "manifest-is-only-a-header",
            archive(HEADER, &[]),
            Outcome::err("invalid-json"),
        );

        // --- the payload against the manifest ---

        let (a, b) = (frame(ops), frame(readme));
        let (la, lb) = (a.len() as u64, b.len() as u64);
        let both = [a.clone(), b.clone()].concat();
        let two = |first: String, second: String, payload: &[u8]| {
            archive(&manifest_with(&[first, second]), payload)
        };

        case(
            "payload-has-bytes-after-the-last-file",
            [good.clone(), vec![0]].concat(),
            Outcome::err("invalid-archive"),
        );
        case(
            "payload-is-cut-short",
            good[..good.len() - 1].to_vec(),
            Outcome::err("invalid-archive"),
        );
        case(
            "payload-is-missing",
            good[..good.len() - payload.len()].to_vec(),
            Outcome::err("invalid-archive"),
        );
        case(
            "payload-without-files",
            archive(&manifest_with(&[dir("bin")]), &a),
            Outcome::err("invalid-archive"),
        );
        case(
            "first-file-not-at-the-start",
            archive(
                &manifest_with(&[file("bin/ops", ops, 1, la)]),
                &[vec![0], a.clone()].concat(),
            ),
            Outcome::err("invalid-archive"),
        );
        case(
            "a-gap-between-files",
            two(
                file("a", ops, 0, la),
                file("b", readme, la + 1, lb),
                &[a.clone(), vec![0], b.clone()].concat(),
            ),
            Outcome::err("invalid-archive"),
        );
        case(
            "files-overlap",
            two(file("a", ops, 0, la), file("b", readme, la - 1, lb), &both),
            Outcome::err("invalid-archive"),
        );
        // two files cannot share their contents
        case(
            "two-files-at-one-offset",
            two(file("a", ops, 0, la), file("b", ops, 0, la), &a),
            Outcome::err("invalid-archive"),
        );
        // the payload is in the order of the paths
        case(
            "files-in-another-order-than-their-paths",
            two(file("a", readme, la, lb), file("b", ops, 0, la), &both),
            Outcome::err("invalid-archive"),
        );
        case(
            "an-empty-file-that-takes-bytes",
            archive(&manifest_with(&[file("a", b"", 0, 9)]), &frame(b"")),
            Outcome::err("invalid-archive"),
        );
        case(
            "a-file-that-takes-no-bytes",
            archive(&manifest_with(&[file("a", ops, 0, 0)]), &[]),
            Outcome::err("invalid-archive"),
        );
        case(
            "offsets-that-overflow",
            two(
                file("a", ops, 0, u64::MAX),
                file("b", readme, u64::MAX, 1),
                &both,
            ),
            Outcome::err("invalid-archive"),
        );

        // --- the contents against the manifest ---

        let one = |action: String, payload: &[u8]| archive(&manifest_with(&[action]), payload);
        case(
            "contents-with-another-digest",
            one(
                file_stating("bin/ops", &Digest::of(readme), 0, la, ops.len()),
                &a,
            ),
            Outcome::err("contents-mismatch"),
        );
        case(
            "contents-one-byte-changed",
            one(
                file("bin/ops", ops, 0, la),
                &frame(b"#!/bin/sh\necho 0ps\n"),
            ),
            Outcome::err("contents-mismatch"),
        );
        case(
            "contents-longer-than-the-size",
            one(
                file_stating("bin/ops", &Digest::of(ops), 0, la, ops.len() - 1),
                &a,
            ),
            Outcome::err("contents-mismatch"),
        );
        case(
            "contents-shorter-than-the-size",
            one(
                file_stating("bin/ops", &Digest::of(ops), 0, la, ops.len() + 1),
                &a,
            ),
            Outcome::err("contents-mismatch"),
        );
        case(
            "contents-not-compressed",
            one(file("bin/ops", ops, 0, ops.len() as u64), ops),
            Outcome::err("contents-mismatch"),
        );
        let mut cut = a.clone();
        cut.pop();
        case(
            "contents-frame-cut-short",
            one(file("bin/ops", ops, 0, la - 1), &cut),
            Outcome::err("contents-mismatch"),
        );
        case(
            "contents-followed-by-other-bytes",
            one(
                file("bin/ops", ops, 0, la + 4),
                &[a.clone(), b"junk".to_vec()].concat(),
            ),
            Outcome::err("contents-mismatch"),
        );
        // a frame that asks for a window of 16 MiB, twice what a reader gives
        let mut wide = vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, 0x70];
        wide.extend(&(((ops.len() as u32) << 3) | 1).to_le_bytes()[..3]);
        wide.extend(ops);
        case(
            "contents-that-need-too-large-a-window",
            one(file("bin/ops", ops, 0, wide.len() as u64), &wide),
            Outcome::err("contents-mismatch"),
        );
        // and one that asks for 9 MiB, the least above what a reader gives
        let mut wider = wide.clone();
        wider[5] = 0x69;
        case(
            "contents-that-need-a-window-just-too-large",
            one(file("bin/ops", ops, 0, wider.len() as u64), &wider),
            Outcome::err("contents-mismatch"),
        );
        // the same frame with a window of 8 MiB is read
        let mut widest = wide.clone();
        widest[5] = 0x68;
        let manifest = manifest_with(&[file("bin/ops", ops, 0, widest.len() as u64)]);
        case(
            "contents-with-the-largest-window",
            archive(&manifest, &widest),
            Outcome::ok(&manifest, &[("bin/ops", ops)]),
        );
        // an empty file has the digest of no bytes
        case(
            "an-empty-file-with-another-digest",
            one(file_stating("a", &Digest::of(ops), 0, 0, 0), &[]),
            Outcome::err("contents-mismatch"),
        );

        out
    }

    vector_tests!("testdata/vectors/archives.json", Layout::Lines);

    /// Every case's archive, damaged in thousands of ways: a byte changed, a
    /// length rewritten, an end cut off, bytes added. Whatever is done to an
    /// archive, it is read or it is refused for what is wrong with it. It
    /// never panics, and never fails as a read of the file itself would:
    /// that would mean a length in it was followed past the end.
    #[test]
    fn a_damaged_archive_is_read_or_refused() {
        // xorshift: the same damage on every run
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut random = move |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % below.max(1) as u64) as usize
        };
        let mut read = 0;
        let mut refused = BTreeMap::new();
        for case in cases() {
            let whole = pelz::hex::decode(&case.archive).unwrap();
            for _ in 0..400 {
                let mut bytes = whole.clone();
                for _ in 0..=random(3) {
                    match random(6) {
                        0 if !bytes.is_empty() => {
                            let at = random(bytes.len());
                            bytes[at] ^= 1 << random(8);
                        }
                        1 if !bytes.is_empty() => {
                            let at = random(bytes.len());
                            bytes[at] = random(256) as u8;
                        }
                        // the preamble and what follows it closely, where
                        // the lengths and the frame headers are
                        2 if !bytes.is_empty() => {
                            let at = random(bytes.len().min(40));
                            bytes[at] = [0, 1, 0x7f, 0x80, 0xff][random(5)];
                        }
                        3 => bytes.truncate(random(bytes.len() + 1)),
                        4 => bytes.extend((0..random(64)).map(|_| random(256) as u8)),
                        _ if bytes.len() > 1 => {
                            let (from, to) = (random(bytes.len()), random(bytes.len()));
                            bytes[to] = bytes[from];
                        }
                        _ => {}
                    }
                }
                let outcome = Case {
                    name: case.name.clone(),
                    archive: pelz::hex::encode(&bytes),
                    expect: Outcome::err(""),
                }
                .run();
                assert_ne!(outcome.result, "io", "{}: {}", case.name, case.archive);
                if outcome.result == "ok" {
                    read += 1;
                } else {
                    *refused.entry(outcome.result).or_insert(0) += 1;
                }
            }
        }
        // the damage reaches each part of the reader
        for code in [
            "invalid-archive",
            "unsupported-version",
            "unsupported-compression",
            "contents-mismatch",
            "invalid-json",
        ] {
            assert!(refused.contains_key(code), "{code}: {refused:?}");
        }
        assert!(read > 0, "{refused:?}");
    }
}

mod building {
    use super::*;
    use orbital::{
        Action, Error, Header, Manifest,
        archive::{self, Archive},
        build::{Builder, Contents, Declared, Defaults, Spec, Undeclared},
        opki::{Algorithm, Domain, DomainTrust, PrivateKey, SigningKey, VerifyPolicy, ca},
    };
    use std::{collections::BTreeSet, fs, io::Cursor, os::unix::fs::PermissionsExt, path::Path};
    use time::{Duration, macros::datetime};

    fn header() -> Header {
        Header::from_json(HEADER.as_bytes()).unwrap()
    }

    /// A directory to build from: a script, a readme, an empty file, an empty
    /// directory and a symlink.
    fn tree() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let at = |path: &str| root.path().join(path);
        fs::create_dir_all(at("bin")).unwrap();
        fs::create_dir_all(at("share/doc")).unwrap();
        fs::create_dir_all(at("var/empty")).unwrap();
        fs::write(at("bin/ops"), b"#!/bin/sh\necho ops\n").unwrap();
        fs::write(at("share/doc/README"), b"Orbital\n".repeat(4096)).unwrap();
        fs::write(at("share/empty"), b"").unwrap();
        std::os::unix::fs::symlink("ops", at("bin/orbital")).unwrap();
        for (path, mode) in [
            ("bin", 0o755),
            ("bin/ops", 0o755),
            ("share", 0o755),
            ("share/doc", 0o750),
            ("share/doc/README", 0o640),
            ("share/empty", 0o644),
            ("var", 0o755),
            ("var/empty", 0o700),
        ] {
            fs::set_permissions(at(path), fs::Permissions::from_mode(mode)).unwrap();
        }
        root
    }

    /// Each action as one line: its type, path, and what else it says.
    fn listing(manifest: &Manifest) -> Vec<String> {
        manifest
            .contents()
            .map(|action| match action {
                Action::Dir(dir) => {
                    format!("Dir {} {}:{} {}", dir.path, dir.owner, dir.group, dir.mode)
                }
                Action::File(file) => format!(
                    "File {} {}:{} {} {}",
                    file.path, file.owner, file.group, file.mode, file.size
                ),
                Action::SymLink(link) => format!(
                    "SymLink {} {}:{} -> {}",
                    link.path, link.owner, link.group, link.target
                ),
                Action::Template(template) => format!(
                    "Template {} {}:{} {} {} <- {}",
                    template.path,
                    template.owner,
                    template.group,
                    template.mode,
                    template.name,
                    template.source
                ),
                Action::Signature(_) => unreachable!(),
            })
            .collect()
    }

    fn built(builder: Builder) -> (Manifest, Vec<u8>) {
        let mut bytes = Vec::new();
        let manifest = builder.write(&mut bytes).unwrap();
        (manifest, bytes)
    }

    #[test]
    fn a_directory_is_built_into_an_archive_that_reads_back() {
        let root = tree();
        let mut builder = Builder::new(header());
        builder.add_tree(root.path(), &Defaults::default()).unwrap();
        let (manifest, bytes) = built(builder);

        assert_eq!(
            listing(&manifest),
            [
                "Dir bin root:root 0755",
                "File bin/ops root:root 0755 19",
                "SymLink bin/orbital root:root -> ops",
                "Dir share root:root 0755",
                "Dir share/doc root:root 0750",
                "File share/doc/README root:root 0640 32768",
                "File share/empty root:root 0644 0",
                "Dir var root:root 0755",
                "Dir var/empty root:root 0700",
            ]
        );

        let mut archive = Archive::open(Cursor::new(&bytes)).unwrap();
        assert_eq!(archive.manifest(), &manifest);
        archive.check_contents().unwrap();
        // 32 KiB of one line over and over takes far less than that
        assert!(bytes.len() < 4096, "{}", bytes.len());

        let dest = tempfile::tempdir().unwrap();
        let dest = dest.path().join("out");
        archive.extract(&dest).unwrap();
        assert_eq!(
            fs::read(dest.join("bin/ops")).unwrap(),
            b"#!/bin/sh\necho ops\n"
        );
        assert_eq!(
            fs::read(dest.join("share/doc/README")).unwrap(),
            b"Orbital\n".repeat(4096)
        );
        assert_eq!(fs::read(dest.join("share/empty")).unwrap(), b"");
        assert_eq!(
            fs::read_link(dest.join("bin/orbital")).unwrap(),
            Path::new("ops")
        );
        assert!(dest.join("var/empty").is_dir());
        let mode =
            |path: &str| fs::metadata(dest.join(path)).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode("bin/ops"), 0o755);
        assert_eq!(mode("share/doc"), 0o750);
        assert_eq!(mode("share/doc/README"), 0o640);
        assert_eq!(mode("var/empty"), 0o700);

        // building the same directory again gives the same archive
        let mut again = Builder::new(header());
        again.add_tree(root.path(), &Defaults::default()).unwrap();
        assert_eq!(built(again).1, bytes);
    }

    #[test]
    fn the_level_changes_the_size_and_not_what_is_read() {
        let contents: Vec<u8> = (0..200_000u32)
            .flat_map(|n| (n.wrapping_mul(n) % 251).to_le_bytes())
            .collect();
        let build = |level| {
            let mut builder = Builder::new(header());
            builder.level(level);
            let root = "root".parse::<orbital::Owner>().unwrap();
            builder
                .file(
                    "data".parse().unwrap(),
                    root.clone(),
                    root,
                    "0644".parse().unwrap(),
                    Contents::Bytes(contents.clone()),
                )
                .unwrap();
            built(builder)
        };
        let (fast, small) = (build(1), build(19));
        assert!(small.1.len() < fast.1.len());
        for (manifest, bytes) in [fast, small] {
            let mut archive = Archive::open(Cursor::new(&bytes)).unwrap();
            let Some(Action::File(file)) = manifest.contents().next() else {
                panic!("no file");
            };
            let mut read = Vec::new();
            archive.read_file(&file.path, &mut read).unwrap();
            assert_eq!(read, contents);
        }
    }

    /// The window a Zstandard frame asks its reader for, as a power of two,
    /// or `None` for a frame that says how long its contents are instead.
    fn window_log(frame: &[u8]) -> Option<u32> {
        assert_eq!(frame[..4], [0x28, 0xb5, 0x2f, 0xfd]);
        // the bit that says the frame is one segment, with no window stated
        (frame[4] & 0x20 == 0).then(|| 10 + u32::from(frame[5] >> 3))
    }

    #[test]
    fn every_level_writes_what_a_reader_allows() {
        // longer than the largest block, so that it is not one segment
        let contents: Vec<u8> = (0..300_000u32)
            .map(|n| (n.wrapping_mul(n) % 251) as u8)
            .collect();
        let mut most = 0;
        for level in 1..=22 {
            let mut builder = Builder::new(header());
            builder.level(level).jobs(1);
            let owner = || "root".parse().unwrap();
            builder
                .file(
                    "share/data".parse().unwrap(),
                    owner(),
                    owner(),
                    orbital::Mode::new(0o644).unwrap(),
                    Contents::Bytes(contents.clone()),
                )
                .unwrap();
            let (manifest, bytes) = built(builder);
            let mut archive = Archive::open(Cursor::new(&bytes)).unwrap();
            let mut read = Vec::new();
            archive
                .read_file(&"share/data".parse().unwrap(), &mut read)
                .unwrap();
            assert!(read == contents, "level {level}");

            // what each frame asks for, the manifest's and the file's
            let Some(Action::File(file)) = manifest.contents().next() else {
                panic!("a file");
            };
            let payload = bytes.len() - file.csize as usize;
            for frame in [&bytes[16..], &bytes[payload..]] {
                if let Some(log) = window_log(frame) {
                    assert!(log <= 23, "level {level} asks for a window of 2^{log}");
                    most = most.max(log);
                }
            }
        }
        // the highest level reaches the limit and does not pass it
        assert_eq!(most, 23);

        // a level above the highest is taken for the highest, and one below
        // the lowest for the lowest
        let at = |level: i32| {
            let mut builder = Builder::new(header());
            builder.level(level).jobs(1);
            let owner = || "root".parse().unwrap();
            builder
                .file(
                    "share/data".parse().unwrap(),
                    owner(),
                    owner(),
                    orbital::Mode::new(0o644).unwrap(),
                    Contents::Bytes(contents.clone()),
                )
                .unwrap();
            built(builder).1
        };
        assert!(at(22) == at(19) && at(99) == at(19));
        assert!(at(0) == at(1) && at(-5) == at(1));
        assert!(at(1) != at(19));
    }

    #[test]
    fn an_archive_is_written_under_its_name() {
        let root = tree();
        let out = tempfile::tempdir().unwrap();
        let mut builder = Builder::new(header());
        builder.add_tree(root.path(), &Defaults::default()).unwrap();
        let (manifest, path) = builder.write_into(out.path()).unwrap();
        assert_eq!(
            path.file_name().unwrap(),
            "formae@1.2.3_20261221T093000Z-darwin-arm64.opkg"
        );
        assert_eq!(
            archive::file_name(manifest.header()),
            "formae@1.2.3_20261221T093000Z-darwin-arm64.opkg"
        );
        let archive = Archive::open(fs::File::open(&path).unwrap()).unwrap();
        assert_eq!(archive.manifest(), &manifest);
        // nothing else is left beside it
        assert_eq!(fs::read_dir(out.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_named() {
        let tree = tree();
        let mut builder = Builder::new(header());
        builder.add_tree(tree.path(), &Defaults::default()).unwrap();
        // gone between being found and being read
        let gone = tree.path().join("share/doc/README");
        fs::remove_file(&gone).unwrap();
        let error = builder.write(&mut Vec::new()).unwrap_err();
        assert!(matches!(error, Error::Io(_)), "{error:?}");
        assert!(
            error.to_string().contains(&gone.display().to_string()),
            "{error}"
        );

        // and a place that cannot be written to
        let (_, bytes) = built({
            let mut builder = Builder::new(header());
            builder.add_tree(tree.path(), &Defaults::default()).unwrap();
            builder
        });
        let locked = tempfile::tempdir().unwrap();
        fs::set_permissions(locked.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let dest = locked.path().join("out");
        let error = Archive::open(Cursor::new(&bytes))
            .unwrap()
            .extract(&dest)
            .unwrap_err();
        fs::set_permissions(locked.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(error, Error::Io(_)), "{error:?}");
        assert!(
            error.to_string().contains(&dest.display().to_string()),
            "{error}"
        );
    }

    /// A builder of `count` files of many sizes, some of them empty, half
    /// held in memory and half on disk under `root`.
    fn many(count: usize, root: &std::path::Path) -> Builder {
        let mut builder = Builder::new(header());
        let owner = || "root".parse().unwrap();
        for index in 0..count {
            let size = match index % 7 {
                0 => 0,
                1 => 1,
                2 => 70_000,
                _ => index * 97 % 5000,
            };
            let contents: Vec<u8> = (0..size)
                .map(|byte| (byte * (index + 3) % 251) as u8)
                .collect();
            let path = format!("files/{:03}/{index}", index % 10).parse().unwrap();
            let contents = if index % 2 == 0 {
                Contents::Bytes(contents)
            } else {
                let place = root.join(index.to_string());
                fs::write(&place, contents).unwrap();
                Contents::Path(place)
            };
            builder
                .file(
                    path,
                    owner(),
                    owner(),
                    orbital::Mode::new(0o644).unwrap(),
                    contents,
                )
                .unwrap();
        }
        builder
    }

    #[test]
    fn how_many_files_are_compressed_at_once_does_not_change_the_archive() {
        let root = tempfile::tempdir().unwrap();
        let builder = many(240, root.path());
        let (manifest, bytes) = built({
            let mut builder = builder.clone();
            builder.jobs(1);
            builder
        });
        for jobs in [2, 3, 8, 64, 1000] {
            let mut builder = builder.clone();
            builder.jobs(jobs);
            let (again, same) = built(builder);
            assert_eq!(again, manifest, "{jobs}");
            assert!(same == bytes, "{jobs} at once gave another archive");
        }
        // and as many as the builder chooses for itself
        assert!(built(builder.clone()).1 == bytes);

        // what was written is what went in
        let mut archive = Archive::open(Cursor::new(&bytes)).unwrap();
        archive.check_contents().unwrap();
        let files: Vec<_> = manifest
            .contents()
            .filter_map(|action| match action {
                Action::File(file) => Some(file.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(files.len(), 240);
        for file in &files {
            let index: usize = file
                .path
                .as_str()
                .rsplit('/')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            let mut contents = Vec::new();
            archive.read_file(&file.path, &mut contents).unwrap();
            assert_eq!(contents.len() as u64, file.size, "{}", file.path);
            assert!(
                contents
                    .iter()
                    .enumerate()
                    .all(|(byte, value)| *value == (byte * (index + 3) % 251) as u8),
                "{}",
                file.path
            );
        }
    }

    #[test]
    fn the_first_file_that_fails_is_the_one_reported() {
        let root = tempfile::tempdir().unwrap();
        let builder = many(240, root.path());
        // all three are in files/001, where 141 comes first: paths are in
        // the order of their text
        for gone in ["211", "141", "41"] {
            fs::remove_file(root.path().join(gone)).unwrap();
        }
        for jobs in [1, 2, 8, 64] {
            let mut builder = builder.clone();
            builder.jobs(jobs);
            let error = builder.write(&mut Vec::new()).unwrap_err();
            let named = root.path().join("141").display().to_string();
            assert!(error.to_string().starts_with(&named), "{jobs}: {error}");
        }
    }

    #[test]
    fn a_file_is_read_after_one_that_could_not_be() {
        let mut builder = Builder::new(header());
        let owner = || "root".parse().unwrap();
        let mode = orbital::Mode::new(0o644).unwrap();
        for (path, contents) in [("a", &b"first"[..]), ("b", b"second"), ("c", b"third")] {
            let contents = Contents::Bytes(contents.repeat(100));
            builder
                .file(path.parse().unwrap(), owner(), owner(), mode, contents)
                .unwrap();
        }
        let (manifest, mut bytes) = built(builder);
        let files: Vec<_> = manifest
            .contents()
            .filter_map(|action| match action {
                Action::File(file) => Some(file.clone()),
                _ => None,
            })
            .collect();
        // damage the middle of the second file's contents
        let payload = bytes.len() as u64 - files.iter().map(|file| file.csize).sum::<u64>();
        let middle = payload + files[1].offset + files[1].csize / 2;
        bytes[middle as usize] ^= 0xff;

        let mut archive = Archive::open(Cursor::new(&bytes)).unwrap();
        for _ in 0..2 {
            let mut first = Vec::new();
            archive.read_file(&files[0].path, &mut first).unwrap();
            assert_eq!(first, b"first".repeat(100));
            assert!(matches!(
                archive.read_file(&files[1].path, &mut Vec::new()),
                Err(Error::ContentsMismatch(..))
            ));
            let mut third = Vec::new();
            archive.read_file(&files[2].path, &mut third).unwrap();
            assert_eq!(third, b"third".repeat(100));
        }
    }

    #[test]
    fn a_file_is_read_by_its_path() {
        let tree = tree();
        let mut builder = Builder::new(header());
        builder.add_tree(tree.path(), &Defaults::default()).unwrap();
        let (manifest, bytes) = built(builder);
        let mut archive = Archive::open(Cursor::new(&bytes)).unwrap();
        let path = |text: &str| text.parse::<orbital::TreePath>().unwrap();

        let mut contents = Vec::new();
        archive.read_file(&path("bin/ops"), &mut contents).unwrap();
        assert_eq!(contents, b"#!/bin/sh\necho ops\n");
        let mut empty = Vec::new();
        archive.read_file(&path("share/empty"), &mut empty).unwrap();
        assert!(empty.is_empty());

        // nothing there, a directory, a symlink, and what is beneath a file
        for missing in [
            "bin/opsx",
            "bi",
            "share/doc",
            "bin/orbital",
            "bin/ops/x",
            "zz",
        ] {
            let mut out = Vec::new();
            let read = archive.read_file(&path(missing), &mut out);
            assert!(
                matches!(read, Err(Error::NoSuchFile(_))),
                "{missing}: {read:?}"
            );
            assert!(out.is_empty(), "{missing}");
        }

        // the manifest finds each thing it holds, and nothing else
        for action in manifest.contents() {
            assert_eq!(manifest.at(action.path().unwrap()), Some(action));
        }
        assert_eq!(manifest.at(&path("bin/opsx")), None);
        assert_eq!(manifest.at(&path("a")), None);
        assert_eq!(manifest.at(&path("zz")), None);
    }

    #[test]
    fn a_path_is_added_once() {
        let root: orbital::Owner = "root".parse().unwrap();
        let mut builder = Builder::new(header());
        let mode = "0755".parse().unwrap();
        builder
            .dir("bin".parse().unwrap(), root.clone(), root.clone(), mode)
            .unwrap();
        let again = builder.dir("bin".parse().unwrap(), root.clone(), root, mode);
        assert!(matches!(again, Err(Error::InvalidManifest(_))));
    }

    #[test]
    fn what_is_not_a_file_a_directory_or_a_symlink_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(root.path().join("socket")).unwrap();
        let mut builder = Builder::new(header());
        let added = builder.add_tree(root.path(), &Defaults::default());
        assert!(matches!(added, Err(Error::InvalidSource(_))), "{added:?}");

        let missing =
            Builder::new(header()).add_tree(&root.path().join("nowhere"), &Defaults::default());
        assert!(matches!(missing, Err(Error::InvalidSource(_))));
    }

    #[test]
    fn a_template_is_added_with_the_file_it_is_made_from() {
        let root: orbital::Owner = "root".parse().unwrap();
        let mode = "0640".parse().unwrap();
        let template = |builder: &mut Builder, path: &str, name: &str, source: &str| {
            builder.template(
                path.parse().unwrap(),
                root.clone(),
                root.clone(),
                mode,
                name.to_string(),
                source.parse().unwrap(),
            )
        };
        let file = |builder: &mut Builder, path: &str| {
            builder
                .file(
                    path.parse().unwrap(),
                    root.clone(),
                    root.clone(),
                    mode,
                    Contents::Bytes(b"port = <%= cfg.ops.port %>\n".to_vec()),
                )
                .unwrap()
        };

        // the file may be added after the template that names it
        let mut builder = Builder::new(header());
        template(
            &mut builder,
            "etc/ops.conf",
            "ops.conf",
            "share/ops.conf.otpl",
        )
        .unwrap();
        file(&mut builder, "share/ops.conf.otpl");
        let (manifest, bytes) = built(builder);
        assert_eq!(
            listing(&manifest),
            [
                "Template etc/ops.conf root:root 0640 ops.conf <- share/ops.conf.otpl",
                "File share/ops.conf.otpl root:root 0640 27",
            ]
        );
        let mut archive = Archive::open(Cursor::new(&bytes)).unwrap();
        assert_eq!(archive.manifest(), &manifest);
        archive.check_contents().unwrap();
        // it has no contents to read
        let read = archive.read_file(&"etc/ops.conf".parse().unwrap(), &mut Vec::new());
        assert!(matches!(read, Err(Error::NoSuchFile(_))), "{read:?}");

        // a name that is not one
        for name in ["", "etc/ops.conf", "ops conf", &"a".repeat(65)] {
            let mut builder = Builder::new(header());
            let added = template(&mut builder, "etc/ops.conf", name, "share/ops.conf.otpl");
            assert!(matches!(added, Err(Error::InvalidAction(_))), "{name:?}");
        }
        // a path that something is at
        let mut builder = Builder::new(header());
        file(&mut builder, "etc/ops.conf");
        let added = template(&mut builder, "etc/ops.conf", "ops.conf", "etc/ops.conf");
        assert!(matches!(added, Err(Error::InvalidManifest(_))), "{added:?}");
        // a source that is no file of the package, said before anything is written
        let mut builder = Builder::new(header());
        template(
            &mut builder,
            "etc/ops.conf",
            "ops.conf",
            "share/ops.conf.otpl",
        )
        .unwrap();
        let mut bytes = Vec::new();
        let written = builder.write(&mut bytes);
        assert!(
            matches!(written, Err(Error::InvalidManifest(_))),
            "{written:?}"
        );
        assert!(bytes.is_empty());
        // two of one name
        let mut builder = Builder::new(header());
        file(&mut builder, "share/ops.conf.otpl");
        template(
            &mut builder,
            "etc/a.conf",
            "ops.conf",
            "share/ops.conf.otpl",
        )
        .unwrap();
        template(
            &mut builder,
            "etc/b.conf",
            "ops.conf",
            "share/ops.conf.otpl",
        )
        .unwrap();
        let written = builder.write(&mut Vec::new());
        assert!(
            matches!(written, Err(Error::InvalidManifest(_))),
            "{written:?}"
        );

        // a directory that has something where a template is written to
        let found = tree();
        let mut builder = Builder::new(header());
        template(&mut builder, "share/empty", "empty", "bin/ops").unwrap();
        let added = builder.add_tree(found.path(), &Defaults::default());
        assert!(matches!(added, Err(Error::InvalidSource(_))), "{added:?}");
    }

    fn spec(actions: Vec<Declared>) -> Spec {
        Spec {
            header: header(),
            actions,
        }
    }

    #[test]
    fn what_is_declared_overrides_what_is_found() {
        let root = tree();
        let declared = vec![
            Declared::File {
                path: "bin/ops".parse().unwrap(),
                owner: Some("ops".parse().unwrap()),
                group: None,
                mode: Some("4755".parse().unwrap()),
            },
            // not in the directory at all
            Declared::Dir {
                path: "var/log".parse().unwrap(),
                owner: None,
                group: Some("adm".parse().unwrap()),
                mode: None,
            },
            // in the directory: keeps the mode it has there
            Declared::Dir {
                path: "share/doc".parse().unwrap(),
                owner: Some("doc".parse().unwrap()),
                group: None,
                mode: None,
            },
            Declared::SymLink {
                path: "current".parse().unwrap(),
                owner: None,
                group: None,
                target: "bin/ops".parse().unwrap(),
            },
        ];
        let defaults = Defaults {
            owner: "root".parse().unwrap(),
            group: "wheel".parse().unwrap(),
        };
        let builder = Builder::from_spec(
            spec(declared.clone()),
            root.path(),
            &defaults,
            Undeclared::Include,
        )
        .unwrap();
        let (manifest, bytes) = built(builder);
        assert_eq!(
            listing(&manifest),
            [
                "Dir bin root:wheel 0755",
                "File bin/ops ops:wheel 4755 19",
                "SymLink bin/orbital root:wheel -> ops",
                "SymLink current root:wheel -> bin/ops",
                "Dir share root:wheel 0755",
                "Dir share/doc doc:wheel 0750",
                "File share/doc/README root:wheel 0640 32768",
                "File share/empty root:wheel 0644 0",
                "Dir var root:wheel 0755",
                "Dir var/empty root:wheel 0700",
                "Dir var/log root:adm 0755",
            ]
        );
        Archive::open(Cursor::new(&bytes))
            .unwrap()
            .check_contents()
            .unwrap();

        // restricted to what is declared
        let builder =
            Builder::from_spec(spec(declared), root.path(), &defaults, Undeclared::Leave).unwrap();
        assert_eq!(
            listing(&built(builder).0),
            [
                "File bin/ops ops:wheel 4755 19",
                "SymLink current root:wheel -> bin/ops",
                "Dir share/doc doc:wheel 0750",
                "Dir var/log root:adm 0755",
            ]
        );
    }

    #[test]
    fn a_declared_file_has_to_be_there() {
        let root = tree();
        for path in ["bin/missing", "bin", "bin/orbital"] {
            let declared = vec![Declared::File {
                path: path.parse().unwrap(),
                owner: None,
                group: None,
                mode: None,
            }];
            let builder = Builder::from_spec(
                spec(declared),
                root.path(),
                &Defaults::default(),
                Undeclared::Include,
            );
            assert!(matches!(builder, Err(Error::InvalidSource(_))), "{path}");
        }
        let twice = vec![
            Declared::Dir {
                path: "bin".parse().unwrap(),
                owner: None,
                group: None,
                mode: None,
            };
            2
        ];
        let builder = Builder::from_spec(
            spec(twice),
            root.path(),
            &Defaults::default(),
            Undeclared::Include,
        );
        assert!(matches!(builder, Err(Error::InvalidManifest(_))));
    }

    #[test]
    fn a_signed_archive_verifies_and_keeps_its_payload() {
        let issued = datetime!(2026-12-19 00:00:00 UTC);
        let signed_at = datetime!(2026-12-20 00:00:00 UTC);
        let now = datetime!(2026-12-21 00:00:00 UTC);
        let domain: Domain = "platform.engineering".parse().unwrap();
        let key = || PrivateKey::generate(Algorithm::Ed25519).unwrap();
        let (root_key, issuer_key, signer_key) = (key(), key(), key());
        let at = |name: &str| ca::Params::named(name).not_before(issued);
        let root = ca::root(&domain, &root_key, at("root")).unwrap();
        let issuer =
            ca::issuer(&root, &root_key, &issuer_key.public_key_der(), at("issuer")).unwrap();
        let signer = ca::signer(
            &issuer,
            &issuer_key,
            &signer_key.public_key_der(),
            at("release"),
        )
        .unwrap();
        let trust = DomainTrust {
            domain: domain.clone(),
            authority: domain,
            roots: BTreeSet::from([root.key_id()]),
            certs: vec![root, issuer, signer],
            fetched_at: now - Duration::hours(1),
            expires_at: now + Duration::hours(1),
        };
        let policy = VerifyPolicy::at(now);

        let tree = tree();
        let mut builder = Builder::new(header());
        builder.add_tree(tree.path(), &Defaults::default()).unwrap();
        let (unsigned, bytes) = built(builder);
        let mut archive = Archive::open(Cursor::new(&bytes)).unwrap();
        assert!(matches!(
            archive.manifest().verify(&trust, &policy),
            Err(Error::NoSignature)
        ));

        let mut signed = Vec::new();
        let manifest = archive.sign(&signer_key, signed_at, &mut signed).unwrap();
        let mut archive = Archive::open(Cursor::new(&signed)).unwrap();
        assert_eq!(archive.manifest(), &manifest);
        assert_eq!(manifest.signing_json(), unsigned.to_json());
        archive.manifest().verify(&trust, &policy).unwrap();
        archive.check_contents().unwrap();
        // a file is found among the contents, which the signature comes after
        let mut ops = Vec::new();
        archive
            .read_file(&"bin/ops".parse().unwrap(), &mut ops)
            .unwrap();
        assert_eq!(ops, b"#!/bin/sh\necho ops\n");

        // signing again with the same key replaces the signature
        let mut again = Vec::new();
        let resigned = archive
            .sign(&signer_key, signed_at + Duration::hours(1), &mut again)
            .unwrap();
        assert_eq!(resigned.signatures().count(), 1);
        Archive::open(Cursor::new(&again))
            .unwrap()
            .check_contents()
            .unwrap();

        // a manifest that differs in more than signatures is not written
        let other = Manifest::from_json(manifest_with(&[dir("bin")]).as_bytes()).unwrap();
        let mut out = Vec::new();
        assert!(matches!(
            archive.write_with(&other, &mut out),
            Err(Error::InvalidManifest(_))
        ));
        assert!(out.is_empty());
    }

    #[test]
    fn extracting_needs_an_empty_place() {
        let (_, bytes) = package(&[("bin/ops", b"#!/bin/sh\n")], &[dir("bin")]);
        let mut archive = Archive::open(Cursor::new(&bytes)).unwrap();
        let dest = tempfile::tempdir().unwrap();

        // an empty directory that is there already
        archive.extract(dest.path()).unwrap();
        assert_eq!(
            fs::read(dest.path().join("bin/ops")).unwrap(),
            b"#!/bin/sh\n"
        );
        // now it is not empty
        assert!(matches!(
            archive.extract(dest.path()),
            Err(Error::InvalidSource(_))
        ));
        // a file is not a place to extract to
        assert!(matches!(
            archive.extract(&dest.path().join("bin/ops")),
            Err(Error::InvalidSource(_))
        ));
    }

    #[test]
    fn extracting_checks_every_file() {
        let ops: &[u8] = b"#!/bin/sh\necho ops\n";
        let packed = frame(b"#!/bin/sh\necho 0ps\n");
        let manifest = manifest_with(&[file("bin/ops", ops, 0, packed.len() as u64)]);
        let bytes = archive(&manifest, &packed);
        let mut archive = Archive::open(Cursor::new(&bytes)).unwrap();
        let dest = tempfile::tempdir().unwrap();
        assert!(matches!(
            archive.extract(dest.path()),
            Err(Error::ContentsMismatch(..))
        ));
    }

    #[test]
    fn a_directory_that_cannot_be_written_to_still_gets_its_contents() {
        let ops: &[u8] = b"#!/bin/sh\n";
        let packed = frame(ops);
        let locked = r#"{"type":"Dir","path":"bin","owner":"root","group":"admin","mode":"0555"}"#
            .to_string();
        let manifest = manifest_with(&[locked, file("bin/ops", ops, 0, packed.len() as u64)]);
        let bytes = archive(&manifest, &packed);
        let dest = tempfile::tempdir().unwrap();
        Archive::open(Cursor::new(&bytes))
            .unwrap()
            .extract(dest.path())
            .unwrap();
        let bin = dest.path().join("bin");
        assert_eq!(fs::read(bin.join("ops")).unwrap(), ops);
        assert_eq!(
            fs::metadata(&bin).unwrap().permissions().mode() & 0o777,
            0o555
        );
        // so the directory can be removed again
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn extracting_leaves_out_the_bits_that_change_who_a_file_runs_as() {
        let ops: &[u8] = b"#!/bin/sh\n";
        let packed = frame(ops);
        let setuid = file("ops", ops, 0, packed.len() as u64).replace("0644", "4755");
        let bytes = archive(&manifest_with(&[setuid]), &packed);
        let dest = tempfile::tempdir().unwrap();
        Archive::open(Cursor::new(&bytes))
            .unwrap()
            .extract(dest.path())
            .unwrap();
        let mode = fs::metadata(dest.path().join("ops"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o7777, 0o755);
    }
}
