//! Headers and manifests as JSON, and the signatures over them, against the
//! rules in `Design.md`.
//!
//! The same cases are the cross-implementation test vectors. After changing
//! the cases, regenerate the files:
//!
//!     cargo test -- --ignored regenerate_vectors

mod common;

use common::Parsed;
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};

/// The header every case starts from, in the one form it is written in.
const HEADER: &str = concat!(
    r#"{"v":1,"name":"formae","version":"1.2.3_20261221T093000Z","publisher":"platform.engineering","#,
    r#""arch":"arm64","os":"darwin","summary":"Infrastructure as code","description":"","#,
    r#""requirements":[],"metadata":{}}"#
);

const DIGEST_A: &str = "sha512:cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e";

/// `HEADER` with one piece of text swapped for another.
fn header_with(from: &str, to: &str) -> String {
    assert!(HEADER.contains(from), "{from}");
    HEADER.replacen(from, to, 1)
}

/// A manifest: `HEADER` with these actions, as JSON text.
fn manifest_with(actions: &str) -> String {
    format!(
        "{},\"actions\":[{actions}]}}",
        HEADER.strip_suffix('}').unwrap()
    )
}

fn dir(path: &str) -> String {
    format!(r#"{{"type":"Dir","path":"{path}","owner":"root","group":"admin","mode":"0755"}}"#)
}

fn file(path: &str) -> String {
    format!(
        r#"{{"type":"File","path":"{path}","owner":"root","group":"admin","mode":"0644","digest":"{DIGEST_A}","offset":0,"csize":10,"size":20}}"#
    )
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

/// An opki envelope that is well formed and signs nothing.
fn envelope(key: char) -> String {
    format!(
        r#"{{"v":1,"alg":"ed25519","key_id":"{}","signed_at":"2026-12-21T09:30:00Z","digest":"{DIGEST_A}","sig":"AAAA"}}"#,
        key.to_string().repeat(64)
    )
}

/// The digest and signature of one part of a signature.
fn part() -> String {
    format!(r#"{{"digest":"{DIGEST_A}","sig":"AAAA"}}"#)
}

/// A signature action that is well formed and signs nothing.
fn signature(key: char) -> String {
    format!(
        r#"{{"type":"Signature","v":1,"alg":"ed25519","key_id":"{}","signed_at":"2026-12-21T09:30:00Z","header":{},"manifest":{}}}"#,
        key.to_string().repeat(64),
        part(),
        part()
    )
}

mod json {
    use super::*;
    use orbital::{Header, Manifest};

    /// Reading `json` as a `header` or a `manifest`.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Case {
        name: String,
        kind: String,
        /// The text to read. Not always JSON.
        json: String,
        /// `ok` and the one form it is written back in, or an error code.
        expect: Parsed,
    }

    impl Case {
        fn run(&self) -> Parsed {
            let written = match self.kind.as_str() {
                "header" => Header::from_json(self.json.as_bytes()).and_then(|h| h.to_json()),
                "manifest" => Manifest::from_json(self.json.as_bytes()).map(|m| m.to_json()),
                other => panic!("unknown kind {other}"),
            };
            if let Ok(text) = &written {
                // what is written is read back as itself
                let again = match self.kind.as_str() {
                    "header" => Header::from_json(text.as_bytes()).and_then(|h| h.to_json()),
                    _ => Manifest::from_json(text.as_bytes()).map(|m| m.to_json()),
                };
                assert_eq!(again.as_ref().ok(), Some(text), "{}", self.name);
            }
            Parsed::of(written)
        }
    }

    fn cases() -> Vec<Case> {
        let mut out = Vec::new();
        let mut case = |kind: &str, name: &str, json: String, expect: Parsed| {
            out.push(Case {
                name: format!("{kind}-{name}"),
                kind: kind.to_string(),
                json,
                expect,
            });
        };
        let bad = Parsed::err;
        let ok = |text: &str| Parsed::ok(text);

        // ---- headers: what is accepted, and the one form it is written in ----

        case("header", "as-written", HEADER.to_string(), ok(HEADER));
        case(
            "header",
            "whitespace-and-any-order",
            r#"
            {
                "metadata" : { },
                "requirements" : [ ],
                "description" : "",
                "summary" : "Infrastructure as code",
                "os" : "darwin",
                "arch" : "arm64",
                "publisher" : "platform.engineering",
                "version" : "1.2.3_20261221T093000Z",
                "name" : "formae",
                "v" : 1
            }
            "#
            .replace("\n            ", "\n\t"),
            ok(HEADER),
        );
        let optional = header_with(
            r#""arch""#,
            r#""originator":"Example Corp","license":"Apache-2.0","arch""#,
        );
        case("header", "optional-fields", optional.clone(), ok(&optional));
        case(
            "header",
            "optional-fields-any-order",
            header_with(
                r#""arch""#,
                r#""license":"Apache-2.0","originator":"Example Corp","arch""#,
            ),
            ok(&optional),
        );
        case(
            "header",
            "publisher-normalised",
            header_with("platform.engineering", "Platform.Engineering."),
            ok(HEADER),
        );
        case(
            "header",
            "escapes-read",
            header_with(
                r#""description":"""#,
                r#""description":"caf\u00e9 \/ \uD83D\uDE00 \u003c\u0041\u003E""#,
            ),
            ok(&header_with(
                r#""description":"""#,
                r#""description":"café / 😀 <A>""#,
            )),
        );
        case(
            "header",
            "escapes-written",
            header_with(
                r#""description":"""#,
                r#""description":"a\u0022b\u005cc\u000a\u0009\u003c\u003e\u0026\u00E9""#,
            ),
            ok(&header_with(
                r#""description":"""#,
                r#""description":"a\"b\\c\n\t<>&é""#,
            )),
        );
        case(
            "header",
            "line-separators-as-themselves",
            header_with(r#""description":"""#, r#""description":"\u2028\u2029""#),
            ok(&header_with(
                r#""description":"""#,
                "\"description\":\"\u{2028}\u{2029}\"",
            )),
        );

        let dep = |name: &str, method: &str, rest: &str| {
            format!(r#"{{"name":"{name}","method":"{method}"{rest}}}"#)
        };
        let any = r#","operator":"ANY""#;
        let sorted = [
            dep("a.example/lib", "depends", any),
            dep(
                "a.example/lib",
                "depends",
                r#","operator":"EQ","version":"1.0.0""#,
            ),
            dep(
                "a.example/lib",
                "depends",
                r#","operator":"GTE","version":"1.0.0""#,
            ),
            dep(
                "a.example/lib",
                "depends",
                r#","operator":"GTE","version":"1.0.0_20261221T093000Z""#,
            ),
            dep(
                "a.example/lib",
                "depends",
                r#","operator":"GTE","version":"1.0.1-rc.1""#,
            ),
            dep(
                "a.example/lib",
                "conflicts",
                r#","operator":"LTE","version":"0.9.0""#,
            ),
            dep("a.example/zlib", "depends", any),
            // by publisher before name: as a publisher `a.example` is before
            // `a.example-b`, though as text `a.example-b/x` is before `a.example/lib`
            dep("a.example-b/x", "depends", any),
            dep("platform.engineering/formae", "provides", any),
            dep("platform.engineering/pkl", "depends", any),
            dep(
                "platform.engineering/pkl",
                "conflicts",
                r#","operator":"LTE","version":"0.9.0""#,
            ),
            dep("platform.engineering/pkl", "provides", any),
            dep(
                "platform.engineering/pkl",
                "provides",
                r#","operator":"EQ","version":"2.0.0""#,
            ),
        ];
        let mut shuffled = sorted.to_vec();
        shuffled.reverse();
        shuffled.swap(1, 7);
        shuffled.swap(3, 9);
        case(
            "header",
            "requirements-put-in-order",
            header_with(
                r#""requirements":[]"#,
                &format!(r#""requirements":[{}]"#, shuffled.join(" , ")),
            ),
            ok(&header_with(
                r#""requirements":[]"#,
                &format!(r#""requirements":[{}]"#, sorted.join(",")),
            )),
        );
        case(
            "header",
            "metadata-put-in-order",
            header_with(
                r#""metadata":{}"#,
                r#""metadata":{"b":{"z":"1","a":"2","é":"3","B":"4"," ":"5"},"a":{}," ":{"k":"v"},"ab":{"x":""}}"#,
            ),
            ok(&header_with(
                r#""metadata":{}"#,
                r#""metadata":{" ":{"k":"v"},"a":{},"ab":{"x":""},"b":{" ":"5","B":"4","a":"2","z":"1","é":"3"}}"#,
            )),
        );
        case(
            "header",
            "empty-summary",
            header_with("Infrastructure as code", ""),
            ok(&header_with("Infrastructure as code", "")),
        );
        let longest_summary = "é".repeat(255);
        case(
            "header",
            "summary-255-characters",
            header_with("Infrastructure as code", &longest_summary),
            ok(&header_with("Infrastructure as code", &longest_summary)),
        );
        case(
            "header",
            "all-platforms",
            header_with(
                r#""arch":"arm64","os":"darwin""#,
                r#""arch":"all","os":"all""#,
            ),
            ok(&header_with(
                r#""arch":"arm64","os":"darwin""#,
                r#""arch":"all","os":"all""#,
            )),
        );

        // ---- headers: the shape of the JSON ----

        for (name, json) in [
            ("empty-text", String::new()),
            ("not-json", "formae".to_string()),
            ("an-array", format!("[{HEADER}]")),
            ("a-string", r#""formae""#.to_string()),
            ("null", "null".to_string()),
            ("text-after", format!("{HEADER} x")),
            ("two-values", format!("{HEADER}{HEADER}")),
            (
                "trailing-comma",
                header_with(r#""metadata":{}}"#, r#""metadata":{},}"#),
            ),
            ("byte-order-mark", format!("\u{feff}{HEADER}")),
            ("comment", format!("{HEADER} // the header")),
            ("single-quotes", HEADER.replace('"', "'")),
            ("missing-version-field", header_with(r#""v":1,"#, "")),
            (
                "version-field-is-a-string",
                header_with(r#""v":1,"#, r#""v":"1","#),
            ),
            (
                "version-field-has-a-fraction",
                header_with(r#""v":1,"#, r#""v":1.0,"#),
            ),
            (
                "version-field-is-null",
                header_with(r#""v":1,"#, r#""v":null,"#),
            ),
            ("missing-name", header_with(r#""name":"formae","#, "")),
            (
                "missing-summary",
                header_with(r#""summary":"Infrastructure as code","#, ""),
            ),
            (
                "missing-requirements",
                header_with(r#""requirements":[],"#, ""),
            ),
            ("missing-metadata", header_with(r#","metadata":{}"#, "")),
            (
                "unknown-field",
                header_with(r#""arch""#, r#""homepage":"x","arch""#),
            ),
            (
                "field-name-in-upper-case",
                header_with(r#""name""#, r#""Name""#),
            ),
            (
                "field-given-twice",
                header_with(r#""arch""#, r#""name":"formae","arch""#),
            ),
            (
                "field-given-twice-the-same",
                header_with(r#""os":"darwin""#, r#""os":"darwin","os":"darwin""#),
            ),
            (
                "null-originator",
                header_with(r#""arch""#, r#""originator":null,"arch""#),
            ),
            (
                "null-requirements",
                header_with(r#""requirements":[]"#, r#""requirements":null"#),
            ),
            (
                "null-metadata",
                header_with(r#""metadata":{}"#, r#""metadata":null"#),
            ),
            (
                "name-is-a-number",
                header_with(r#""name":"formae""#, r#""name":1"#),
            ),
            (
                "summary-is-an-array",
                header_with(r#""summary":"Infrastructure as code""#, r#""summary":[]"#),
            ),
            (
                "requirements-is-an-object",
                header_with(r#""requirements":[]"#, r#""requirements":{}"#),
            ),
            (
                "requirement-is-a-string",
                header_with(
                    r#""requirements":[]"#,
                    r#""requirements":["a.example/lib"]"#,
                ),
            ),
            (
                "metadata-is-an-array",
                header_with(r#""metadata":{}"#, r#""metadata":[]"#),
            ),
            (
                "metadata-namespace-is-a-string",
                header_with(r#""metadata":{}"#, r#""metadata":{"a":"b"}"#),
            ),
            (
                "metadata-value-is-a-number",
                header_with(r#""metadata":{}"#, r#""metadata":{"a":{"b":1}}"#),
            ),
            (
                "metadata-value-is-null",
                header_with(r#""metadata":{}"#, r#""metadata":{"a":{"b":null}}"#),
            ),
            (
                "metadata-namespace-given-twice",
                header_with(r#""metadata":{}"#, r#""metadata":{"a":{},"a":{}}"#),
            ),
            (
                "metadata-key-given-twice",
                header_with(r#""metadata":{}"#, r#""metadata":{"a":{"k":"1","k":"2"}}"#),
            ),
            (
                "half-a-surrogate-pair",
                header_with(r#""description":"""#, r#""description":"\ud83d""#),
            ),
            (
                "second-half-of-a-surrogate-pair",
                header_with(r#""description":"""#, r#""description":"\ude00""#),
            ),
            (
                "surrogate-then-something-else",
                header_with(r#""description":"""#, r#""description":"\ud83d\u0041""#),
            ),
            (
                "unknown-escape",
                header_with(r#""description":"""#, r#""description":"\x41""#),
            ),
            (
                "short-unicode-escape",
                header_with(r#""description":"""#, r#""description":"\u41""#),
            ),
            (
                "newline-inside-a-string",
                header_with(r#""description":"""#, "\"description\":\"a\nb\""),
            ),
            (
                "tab-inside-a-string",
                header_with(r#""description":"""#, "\"description\":\"a\tb\""),
            ),
            (
                "unterminated-string",
                header_with(r#""metadata":{}}"#, r#""metadata":{},"x":"y}"#),
            ),
            (
                "nested-too-deeply",
                header_with(
                    r#""metadata":{}"#,
                    &format!(r#""metadata":{}{}"#, "[".repeat(16), "]".repeat(16)),
                ),
            ),
            ("a-manifest", manifest_with("")),
        ] {
            case("header", name, json, bad("invalid-json"));
        }

        // ---- headers: the rules ----

        for (name, json, code) in [
            (
                "format-version-2",
                header_with(r#""v":1,"#, r#""v":2,"#),
                "unsupported-version",
            ),
            (
                "format-version-0",
                header_with(r#""v":1,"#, r#""v":0,"#),
                "unsupported-version",
            ),
            (
                "format-version-2-with-fields-of-its-own",
                header_with(r#""v":1,"name":"formae","#, r#""v":2,"title":"Formae","#),
                "unsupported-version",
            ),
            (
                "description-with-an-escape-character",
                header_with(r#""description":"""#, r#""description":"a\u001b[2Jb""#),
                "invalid-header",
            ),
            (
                "description-with-a-carriage-return",
                header_with(r#""description":"""#, r#""description":"a\rb""#),
                "invalid-header",
            ),
            (
                "description-with-a-nul",
                header_with(r#""description":"""#, r#""description":"a\u0000b""#),
                "invalid-header",
            ),
            (
                "description-with-delete",
                header_with(r#""description":"""#, r#""description":"a\u007fb""#),
                "invalid-header",
            ),
            (
                "description-with-a-c1-control",
                header_with(r#""description":"""#, r#""description":"a\u009b2Jb""#),
                "invalid-header",
            ),
            (
                "summary-with-a-c1-control",
                header_with("Infrastructure as code", r"a\u0085b"),
                "invalid-header",
            ),
            (
                "originator-with-a-newline",
                header_with(r#""arch""#, r#""originator":"a\nb","arch""#),
                "invalid-header",
            ),
            (
                "license-with-a-tab",
                header_with(r#""arch""#, r#""license":"a\tb","arch""#),
                "invalid-header",
            ),
            (
                "metadata-value-with-a-newline",
                header_with(r#""metadata":{}"#, r#""metadata":{"a":{"k":"x\ny"}}"#),
                "invalid-header",
            ),
            (
                "metadata-key-with-an-escape-character",
                header_with(r#""metadata":{}"#, r#""metadata":{"a":{"k\u001b":"v"}}"#),
                "invalid-header",
            ),
            (
                "metadata-empty-namespace",
                header_with(r#""metadata":{}"#, r#""metadata":{"":{"k":"v"}}"#),
                "invalid-header",
            ),
            (
                "metadata-empty-key",
                header_with(r#""metadata":{}"#, r#""metadata":{"a":{"":"v"}}"#),
                "invalid-header",
            ),
            (
                "metadata-key-too-long",
                header_with(
                    r#""metadata":{}"#,
                    &format!(r#""metadata":{{"a":{{"{}":"v"}}}}"#, "k".repeat(256)),
                ),
                "invalid-header",
            ),
            (
                "metadata-value-too-long",
                header_with(
                    r#""metadata":{}"#,
                    &format!(r#""metadata":{{"a":{{"k":"{}"}}}}"#, "é".repeat(1025)),
                ),
                "invalid-header",
            ),
            (
                "metadata-too-many-namespaces",
                header_with(
                    r#""metadata":{}"#,
                    &format!(
                        r#""metadata":{{{}}}"#,
                        (0..65)
                            .map(|n| format!(r#""n{n}":{{}}"#))
                            .collect::<Vec<_>>()
                            .join(",")
                    ),
                ),
                "invalid-header",
            ),
            (
                "metadata-too-many-keys",
                header_with(
                    r#""metadata":{}"#,
                    &format!(
                        r#""metadata":{{"a":{{{}}}}}"#,
                        (0..65)
                            .map(|n| format!(r#""k{n}":"""#))
                            .collect::<Vec<_>>()
                            .join(",")
                    ),
                ),
                "invalid-header",
            ),
            (
                "too-many-requirements",
                header_with(
                    r#""requirements":[]"#,
                    &format!(
                        r#""requirements":[{}]"#,
                        (0..257)
                            .map(|n| dep(&format!("a.example/lib{n}"), "depends", any))
                            .collect::<Vec<_>>()
                            .join(",")
                    ),
                ),
                "invalid-header",
            ),
            (
                "name-not-a-name",
                header_with(r#""name":"formae""#, r#""name":"Formae""#),
                "invalid-name",
            ),
            (
                "name-with-publisher",
                header_with(
                    r#""name":"formae""#,
                    r#""name":"platform.engineering/formae""#,
                ),
                "invalid-name",
            ),
            (
                "empty-name",
                header_with(r#""name":"formae""#, r#""name":"""#),
                "invalid-name",
            ),
            (
                "version-not-a-version",
                header_with("1.2.3_20261221T093000Z", "1.2_20261221T093000Z"),
                "invalid-version",
            ),
            (
                "version-without-a-build-time",
                header_with("1.2.3_20261221T093000Z", "1.2.3"),
                "invalid-header",
            ),
            (
                "publisher-not-a-domain",
                header_with("platform.engineering", "platform engineering"),
                "invalid-domain",
            ),
            (
                "empty-publisher",
                header_with("platform.engineering", ""),
                "invalid-domain",
            ),
            (
                "unknown-os",
                header_with(r#""os":"darwin""#, r#""os":"macos""#),
                "invalid-platform",
            ),
            (
                "unknown-arch",
                header_with(r#""arch":"arm64""#, r#""arch":"aarch64""#),
                "invalid-platform",
            ),
            // each is one, and the two together are no platform
            (
                "darwin-on-x8664",
                header_with(r#""arch":"arm64""#, r#""arch":"x8664""#),
                "invalid-platform",
            ),
            (
                "every-os-on-arm64",
                header_with(r#""os":"darwin""#, r#""os":"all""#),
                "invalid-platform",
            ),
            (
                "empty-originator",
                header_with(r#""arch""#, r#""originator":"","arch""#),
                "invalid-header",
            ),
            (
                "empty-license",
                header_with(r#""arch""#, r#""license":"","arch""#),
                "invalid-header",
            ),
            (
                "originator-too-long",
                header_with(
                    r#""arch""#,
                    &format!(r#""originator":"{}","arch""#, "a".repeat(256)),
                ),
                "invalid-header",
            ),
            (
                "summary-too-long",
                header_with("Infrastructure as code", &"é".repeat(256)),
                "invalid-header",
            ),
            (
                "summary-with-a-newline",
                header_with("Infrastructure as code", r"two\nlines"),
                "invalid-header",
            ),
            (
                "summary-with-a-tab",
                header_with("Infrastructure as code", r"a\tb"),
                "invalid-header",
            ),
            (
                "summary-with-delete",
                header_with("Infrastructure as code", r"a\u007fb"),
                "invalid-header",
            ),
            (
                "description-too-long",
                header_with(
                    r#""description":"""#,
                    &format!(r#""description":"{}""#, "a".repeat(65_536)),
                ),
                "invalid-header",
            ),
            (
                "provides-another-publishers-name",
                header_with(
                    r#""requirements":[]"#,
                    &format!(
                        r#""requirements":[{}]"#,
                        dep("a.example/lib", "provides", any)
                    ),
                ),
                "invalid-header",
            ),
            (
                "provides-with-gte",
                header_with(
                    r#""requirements":[]"#,
                    &format!(
                        r#""requirements":[{}]"#,
                        dep(
                            "platform.engineering/pkl",
                            "provides",
                            r#","operator":"GTE","version":"1.0.0""#
                        )
                    ),
                ),
                "invalid-requirement",
            ),
            (
                "requirement-given-twice",
                header_with(
                    r#""requirements":[]"#,
                    &format!(
                        r#""requirements":[{0},{0}]"#,
                        dep("a.example/lib", "depends", any)
                    ),
                ),
                "invalid-header",
            ),
            (
                "depends-on-itself",
                header_with(
                    r#""requirements":[]"#,
                    &format!(
                        r#""requirements":[{}]"#,
                        dep("platform.engineering/formae", "depends", any)
                    ),
                ),
                "invalid-header",
            ),
            (
                "conflicts-with-itself",
                header_with(
                    r#""requirements":[]"#,
                    &format!(
                        r#""requirements":[{}]"#,
                        dep("platform.engineering/formae", "conflicts", any)
                    ),
                ),
                "invalid-header",
            ),
            (
                "requirement-short-name",
                header_with(
                    r#""requirements":[]"#,
                    &format!(r#""requirements":[{}]"#, dep("lib", "depends", any)),
                ),
                "invalid-name",
            ),
            (
                "requirement-any-with-a-version",
                header_with(
                    r#""requirements":[]"#,
                    &format!(
                        r#""requirements":[{}]"#,
                        dep(
                            "a.example/lib",
                            "depends",
                            r#","operator":"ANY","version":"1.0.0""#
                        )
                    ),
                ),
                "invalid-requirement",
            ),
            (
                "requirement-unknown-operator",
                header_with(
                    r#""requirements":[]"#,
                    &format!(
                        r#""requirements":[{}]"#,
                        dep(
                            "a.example/lib",
                            "depends",
                            r#","operator":"GT","version":"1.0.0""#
                        )
                    ),
                ),
                "invalid-requirement",
            ),
        ] {
            case("header", name, json, bad(code));
        }
        let full_metadata = format!(
            r#""metadata":{{{}}}"#,
            (10..74)
                .map(|n| format!(
                    r#""n{n}":{{"k":"{}"}}"#,
                    if n == 10 {
                        "é".repeat(1024)
                    } else {
                        String::new()
                    }
                ))
                .collect::<Vec<_>>()
                .join(",")
        );
        case(
            "header",
            "metadata-at-its-limits",
            header_with(r#""metadata":{}"#, &full_metadata),
            ok(&header_with(r#""metadata":{}"#, &full_metadata)),
        );
        case(
            "header",
            "description-with-lines-and-tabs",
            header_with(r#""description":"""#, r#""description":"one\n\ttwo\n""#),
            ok(&header_with(
                r#""description":"""#,
                r#""description":"one\n\ttwo\n""#,
            )),
        );
        let longest_description = "a".repeat(65_535);
        case(
            "header",
            "description-65535-characters",
            header_with(
                r#""description":"""#,
                &format!(r#""description":"{longest_description}""#),
            ),
            ok(&header_with(
                r#""description":"""#,
                &format!(r#""description":"{longest_description}""#),
            )),
        );

        // ---- manifests ----

        let contents = [
            dir("bin"),
            file("bin/ops"),
            link("bin/orbital"),
            dir("lib"),
            file("lib-x"),
        ];
        let in_order = manifest_with(&contents.join(","));
        case("manifest", "as-written", in_order.clone(), ok(&in_order));
        case(
            "manifest",
            "actions-put-in-order",
            manifest_with(
                &[
                    &contents[4],
                    &contents[2],
                    &contents[0],
                    &contents[3],
                    &contents[1],
                ]
                .map(String::as_str)
                .join(" ,\n"),
            ),
            ok(&in_order),
        );
        case(
            "manifest",
            "no-actions",
            manifest_with(""),
            ok(&manifest_with("")),
        );
        case(
            "manifest",
            "actions-first",
            format!(
                r#"{{"actions":[{}],{}"#,
                dir("bin"),
                HEADER.strip_prefix('{').unwrap()
            ),
            ok(&manifest_with(&dir("bin"))),
        );
        // paths are ordered as bytes: `a-b` is before `a/c`, and `B` before `a`
        let byte_order = [
            file("B"),
            dir("a"),
            file("a-b"),
            file("a/c"),
            file("a0"),
            file("é"),
        ];
        case(
            "manifest",
            "paths-ordered-as-bytes",
            manifest_with(
                &[
                    &byte_order[5],
                    &byte_order[3],
                    &byte_order[1],
                    &byte_order[4],
                    &byte_order[0],
                    &byte_order[2],
                ]
                .map(String::as_str)
                .join(","),
            ),
            ok(&manifest_with(&byte_order.join(","))),
        );
        case(
            "manifest",
            "file-numbers",
            manifest_with(&file("x").replace(
                r#""offset":0,"csize":10,"size":20"#,
                r#""offset":18446744073709551615,"csize":0,"size":0"#,
            )),
            ok(&manifest_with(&file("x").replace(
                r#""offset":0,"csize":10,"size":20"#,
                r#""offset":18446744073709551615,"csize":0,"size":0"#,
            ))),
        );
        case(
            "manifest",
            "file-fields-any-order",
            manifest_with(&format!(
                r#"{{"size":20,"csize":10,"offset":0,"digest":"{DIGEST_A}","mode":"0644","group":"admin","owner":"root","path":"x","type":"File"}}"#
            )),
            ok(&manifest_with(&file("x"))),
        );
        case(
            "manifest",
            "signatures-last-by-key-id",
            manifest_with(&[signature('b'), file("x"), signature('a'), dir("d")].join(",")),
            ok(&manifest_with(
                &[dir("d"), file("x"), signature('a'), signature('b')].join(","),
            )),
        );
        case(
            "manifest",
            "only-signatures",
            manifest_with(&signature('a')),
            ok(&manifest_with(&signature('a'))),
        );
        case(
            "manifest",
            "signature-fields-any-order",
            manifest_with(&format!(
                r#"{{ "manifest":{{ "sig":"AAAA", "digest":"{DIGEST_A}" }}, "header":{}, "signed_at":"2026-12-21T09:30:00Z", "key_id":"{}", "alg":"ed25519", "v":1, "type":"Signature" }}"#,
                part(),
                "a".repeat(64)
            )),
            ok(&manifest_with(&signature('a'))),
        );
        case(
            "manifest",
            "nested-under-directories",
            manifest_with(&[dir("a"), dir("a/b"), file("a/b/c"), link("a/b/d")].join(",")),
            ok(&manifest_with(
                &[dir("a"), dir("a/b"), file("a/b/c"), link("a/b/d")].join(","),
            )),
        );
        case(
            "manifest",
            "directories-need-not-be-listed",
            manifest_with(&file("a/b/c")),
            ok(&manifest_with(&file("a/b/c"))),
        );

        // ---- templates: written when a tree is configured, from a file of the package ----

        let source = "share/app.conf.otpl";
        // by path, with the others: `etc/app.conf` is after `etc` and before `share/…`
        case(
            "manifest",
            "template",
            manifest_with(
                &[
                    file(source),
                    template("etc/app.conf", "app.conf", source),
                    dir("etc"),
                ]
                .join(","),
            ),
            ok(&manifest_with(
                &[
                    dir("etc"),
                    template("etc/app.conf", "app.conf", source),
                    file(source),
                ]
                .join(","),
            )),
        );
        case(
            "manifest",
            "template-fields-any-order",
            manifest_with(
                &[
                    r#"{ "source":"share/app.conf.otpl", "name":"app.conf", "mode":"0644", "group":"admin", "owner":"root", "path":"etc/app.conf", "type":"Template" }"#
                        .to_string(),
                    file(source),
                ]
                .join(","),
            ),
            ok(&manifest_with(
                &[template("etc/app.conf", "app.conf", source), file(source)].join(","),
            )),
        );
        case(
            "manifest",
            "template-mode-with-every-bit",
            manifest_with(
                &[
                    template("etc/app.conf", "app.conf", source).replace("0644", "7777"),
                    file(source),
                ]
                .join(","),
            ),
            ok(&manifest_with(
                &[
                    template("etc/app.conf", "app.conf", source).replace("0644", "7777"),
                    file(source),
                ]
                .join(","),
            )),
        );
        for (name, called) in [
            ("template-name-of-one-character", "a".to_string()),
            ("template-name-of-64-characters", "a".repeat(64)),
            (
                "template-name-of-every-kind-of-character",
                "App_2.conf-Z".to_string(),
            ),
            ("template-name-of-dots", "..".to_string()),
        ] {
            let actions = [template("etc/app.conf", &called, source), file(source)].join(",");
            case(
                "manifest",
                name,
                manifest_with(&actions),
                ok(&manifest_with(&actions)),
            );
        }
        // one file may be the source of more than one template
        let actions = [
            template("etc/a.conf", "a", source),
            template("etc/b.conf", "b", source),
            file(source),
        ]
        .join(",");
        case(
            "manifest",
            "two-templates-of-one-source",
            manifest_with(&actions),
            ok(&manifest_with(&actions)),
        );
        // a name is a template's, and a path's last part may be the same as another's
        let actions = [
            file("share/a.otpl"),
            file("share/b.otpl"),
            template("x/app.conf", "one", "share/a.otpl"),
            template("y/app.conf", "two", "share/b.otpl"),
        ]
        .join(",");
        case(
            "manifest",
            "two-templates",
            manifest_with(&actions),
            ok(&manifest_with(&actions)),
        );
        let one = |template: String| manifest_with(&[template, file(source)].join(","));
        let good = || template("etc/app.conf", "app.conf", source);
        for (name, json, code) in [
            (
                "template-without-a-name",
                one(good().replace(r#""name":"app.conf","#, "")),
                "invalid-json",
            ),
            (
                "template-without-a-source",
                one(good().replace(r#","source":"share/app.conf.otpl""#, "")),
                "invalid-json",
            ),
            (
                "template-without-a-mode",
                one(good().replace(r#""mode":"0644","#, "")),
                "invalid-json",
            ),
            (
                "template-without-an-owner",
                one(good().replace(r#""owner":"root","#, "")),
                "invalid-json",
            ),
            (
                "template-without-a-path",
                one(good().replace(r#""path":"etc/app.conf","#, "")),
                "invalid-json",
            ),
            (
                "template-with-a-target",
                one(good().replace(r#""name""#, r#""target":"x","name""#)),
                "invalid-json",
            ),
            (
                "template-with-a-digest",
                one(good().replace(r#""name""#, &format!(r#""digest":"{DIGEST_A}","name""#))),
                "invalid-json",
            ),
            (
                "template-name-is-a-number",
                one(good().replace(r#""name":"app.conf""#, r#""name":5"#)),
                "invalid-json",
            ),
            (
                "template-mode-is-a-number",
                one(good().replace(r#""mode":"0644""#, r#""mode":420"#)),
                "invalid-json",
            ),
            (
                "template-type-in-lower-case",
                one(good().replace(r#""type":"Template""#, r#""type":"template""#)),
                "invalid-action",
            ),
            (
                "template-name-is-empty",
                one(template("etc/app.conf", "", source)),
                "invalid-action",
            ),
            (
                "template-name-of-65-characters",
                one(template("etc/app.conf", &"a".repeat(65), source)),
                "invalid-action",
            ),
            (
                "template-name-with-a-slash",
                one(template("etc/app.conf", "etc/app.conf", source)),
                "invalid-action",
            ),
            (
                "template-name-with-a-space",
                one(template("etc/app.conf", "app conf", source)),
                "invalid-action",
            ),
            (
                "template-name-with-a-plus",
                one(template("etc/app.conf", "app+conf", source)),
                "invalid-action",
            ),
            (
                "template-name-with-a-letter-that-is-not-ascii",
                one(template("etc/app.conf", "café", source)),
                "invalid-action",
            ),
            (
                "template-name-with-a-nul",
                one(template("etc/app.conf", r"app\u0000", source)),
                "invalid-action",
            ),
            (
                "template-path-is-absolute",
                one(template("/etc/app.conf", "app.conf", source)),
                "invalid-path",
            ),
            (
                "template-source-is-empty",
                manifest_with(&[template("etc/app.conf", "app.conf", ""), file(source)].join(",")),
                "invalid-path",
            ),
            (
                "template-source-is-absolute",
                manifest_with(
                    &[
                        template("etc/app.conf", "app.conf", "/share/app.conf.otpl"),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-path",
            ),
            (
                "template-source-leaves-the-tree",
                manifest_with(
                    &[
                        template("etc/app.conf", "app.conf", "../share/app.conf.otpl"),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-path",
            ),
            (
                "template-mode-of-three-digits",
                one(good().replace("0644", "644")),
                "invalid-mode",
            ),
            (
                "template-owner-with-a-colon",
                one(good().replace(r#""owner":"root""#, r#""owner":"root:wheel""#)),
                "invalid-owner",
            ),
            (
                "template-source-not-in-the-package",
                manifest_with(&template("etc/app.conf", "app.conf", source)),
                "invalid-manifest",
            ),
            (
                "template-source-is-another-path",
                manifest_with(
                    &[
                        template("etc/app.conf", "app.conf", "share/app.conf"),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-manifest",
            ),
            (
                "template-source-is-a-dir",
                manifest_with(
                    &[template("etc/app.conf", "app.conf", "share"), dir("share")].join(","),
                ),
                "invalid-manifest",
            ),
            (
                "template-source-is-a-symlink",
                manifest_with(
                    &[
                        template("etc/app.conf", "app.conf", "share/x"),
                        link("share/x"),
                    ]
                    .join(","),
                ),
                "invalid-manifest",
            ),
            (
                "template-source-is-a-template",
                manifest_with(
                    &[
                        template("etc/a.conf", "a", "etc/b.conf"),
                        template("etc/b.conf", "b", source),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-manifest",
            ),
            (
                "template-source-is-its-own-path",
                manifest_with(&template("etc/app.conf", "app.conf", "etc/app.conf")),
                "invalid-manifest",
            ),
            // the file at its path is its source, and the path is used twice
            (
                "template-written-over-its-source",
                manifest_with(&[template(source, "app.conf", source), file(source)].join(",")),
                "invalid-manifest",
            ),
            (
                "two-templates-with-one-name",
                manifest_with(
                    &[
                        template("etc/a.conf", "app.conf", source),
                        template("etc/b.conf", "app.conf", source),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-manifest",
            ),
            (
                "path-used-by-two-templates",
                manifest_with(
                    &[
                        template("etc/app.conf", "a", source),
                        template("etc/app.conf", "b", source),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-manifest",
            ),
            (
                "path-used-by-a-file-and-a-template",
                manifest_with(
                    &[
                        file("etc/app.conf"),
                        template("etc/app.conf", "app.conf", source),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-manifest",
            ),
            (
                "path-used-by-a-dir-and-a-template",
                manifest_with(
                    &[
                        dir("etc/app.conf"),
                        template("etc/app.conf", "app.conf", source),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-manifest",
            ),
            (
                "path-used-by-a-symlink-and-a-template",
                manifest_with(
                    &[
                        link("etc/app.conf"),
                        template("etc/app.conf", "app.conf", source),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-manifest",
            ),
            (
                "file-beneath-a-template",
                manifest_with(
                    &[
                        template("etc/app.conf", "app.conf", source),
                        file("etc/app.conf/x"),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-manifest",
            ),
            (
                "dir-beneath-a-template",
                manifest_with(
                    &[
                        template("etc/app.conf", "app.conf", source),
                        dir("etc/app.conf/a/b"),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-manifest",
            ),
            (
                "template-beneath-a-file",
                manifest_with(
                    &[
                        file("etc"),
                        template("etc/app.conf", "app.conf", source),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-manifest",
            ),
            (
                "template-beneath-a-template",
                manifest_with(
                    &[
                        template("etc", "a", source),
                        template("etc/app.conf", "b", source),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-manifest",
            ),
            // its source is a file, and so nothing is inside it
            (
                "template-beneath-its-source",
                manifest_with(
                    &[
                        template("share/app.conf.otpl/out", "app.conf", source),
                        file(source),
                    ]
                    .join(","),
                ),
                "invalid-manifest",
            ),
        ] {
            case("manifest", name, json, bad(code));
        }

        let no_actions = HEADER.to_string();
        for (name, json, code) in [
            ("a-header", no_actions, "invalid-json"),
            (
                "actions-is-null",
                manifest_with("").replace(r#""actions":[]"#, r#""actions":null"#),
                "invalid-json",
            ),
            (
                "actions-is-an-object",
                manifest_with("").replace(r#""actions":[]"#, r#""actions":{}"#),
                "invalid-json",
            ),
            (
                "action-is-a-string",
                manifest_with(r#""bin""#),
                "invalid-json",
            ),
            (
                "action-without-a-type",
                manifest_with(&dir("bin").replace(r#""type":"Dir","#, "")),
                "invalid-json",
            ),
            (
                "action-type-is-a-number",
                manifest_with(&dir("bin").replace(r#""type":"Dir""#, r#""type":1"#)),
                "invalid-json",
            ),
            (
                "unknown-action-type",
                manifest_with(&dir("bin").replace(r#""type":"Dir""#, r#""type":"Device""#)),
                "invalid-action",
            ),
            (
                "action-type-in-lower-case",
                manifest_with(&dir("bin").replace(r#""type":"Dir""#, r#""type":"dir""#)),
                "invalid-action",
            ),
            (
                "dir-with-a-digest",
                manifest_with(
                    &dir("bin").replace(r#""mode""#, &format!(r#""digest":"{DIGEST_A}","mode""#)),
                ),
                "invalid-json",
            ),
            (
                "dir-without-a-mode",
                manifest_with(&dir("bin").replace(r#","mode":"0755""#, "")),
                "invalid-json",
            ),
            (
                "file-without-a-digest",
                manifest_with(&file("x").replace(&format!(r#""digest":"{DIGEST_A}","#), "")),
                "invalid-json",
            ),
            (
                "file-with-a-target",
                manifest_with(&file("x").replace(r#""mode""#, r#""target":"y","mode""#)),
                "invalid-json",
            ),
            (
                "symlink-with-a-mode",
                manifest_with(&link("x").replace(r#""target""#, r#""mode":"0777","target""#)),
                "invalid-json",
            ),
            (
                "action-field-given-twice",
                manifest_with(&dir("bin").replace(r#""mode""#, r#""path":"bin","mode""#)),
                "invalid-json",
            ),
            (
                "type-given-twice",
                manifest_with(&dir("bin").replace(r#""mode""#, r#""type":"Dir","mode""#)),
                "invalid-json",
            ),
            (
                "size-is-a-string",
                manifest_with(&file("x").replace(r#""size":20"#, r#""size":"20""#)),
                "invalid-json",
            ),
            (
                "size-is-negative",
                manifest_with(&file("x").replace(r#""size":20"#, r#""size":-1"#)),
                "invalid-json",
            ),
            (
                "size-is-negative-zero",
                manifest_with(&file("x").replace(r#""size":20"#, r#""size":-0"#)),
                "invalid-json",
            ),
            (
                "size-has-a-fraction",
                manifest_with(&file("x").replace(r#""size":20"#, r#""size":20.0"#)),
                "invalid-json",
            ),
            (
                "size-has-an-exponent",
                manifest_with(&file("x").replace(r#""size":20"#, r#""size":2e1"#)),
                "invalid-json",
            ),
            (
                "size-has-a-leading-zero",
                manifest_with(&file("x").replace(r#""size":20"#, r#""size":020"#)),
                "invalid-json",
            ),
            (
                "size-too-large",
                manifest_with(&file("x").replace(r#""size":20"#, r#""size":18446744073709551616"#)),
                "invalid-json",
            ),
            (
                "mode-is-a-number",
                manifest_with(&dir("bin").replace(r#""mode":"0755""#, r#""mode":755"#)),
                "invalid-json",
            ),
            (
                "path-leaves-the-tree",
                manifest_with(&file("../etc/passwd")),
                "invalid-path",
            ),
            (
                "path-is-absolute",
                manifest_with(&file("/etc/passwd")),
                "invalid-path",
            ),
            (
                "path-has-a-dot",
                manifest_with(&dir("bin/./x")),
                "invalid-path",
            ),
            (
                "path-ends-in-a-slash",
                manifest_with(&dir("bin/")),
                "invalid-path",
            ),
            ("path-is-empty", manifest_with(&dir("")), "invalid-path"),
            (
                "path-has-a-nul",
                manifest_with(&dir(r"bin\u0000x")),
                "invalid-path",
            ),
            (
                "target-is-empty",
                manifest_with(&link("x").replace("../lib/x", "")),
                "invalid-path",
            ),
            (
                "mode-of-three-digits",
                manifest_with(&dir("bin").replace("0755", "755")),
                "invalid-mode",
            ),
            (
                "mode-not-octal",
                manifest_with(&dir("bin").replace("0755", "0855")),
                "invalid-mode",
            ),
            (
                "owner-is-empty",
                manifest_with(&dir("bin").replace(r#""owner":"root""#, r#""owner":"""#)),
                "invalid-owner",
            ),
            (
                "group-has-a-colon",
                manifest_with(&dir("bin").replace(r#""group":"admin""#, r#""group":"a:b""#)),
                "invalid-owner",
            ),
            (
                "digest-of-another-kind",
                manifest_with(&file("x").replace(
                    DIGEST_A,
                    "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                )),
                "invalid-digest",
            ),
            (
                "digest-in-upper-case",
                manifest_with(&file("x").replace(
                    DIGEST_A,
                    &DIGEST_A.to_uppercase().replace("SHA512", "sha512"),
                )),
                "invalid-digest",
            ),
            (
                "digest-is-empty",
                manifest_with(&file("x").replace(DIGEST_A, "")),
                "invalid-digest",
            ),
            (
                "path-used-twice",
                manifest_with(&[file("x"), file("x")].join(",")),
                "invalid-manifest",
            ),
            (
                "path-used-by-a-dir-and-a-file",
                manifest_with(&[dir("x"), file("x")].join(",")),
                "invalid-manifest",
            ),
            (
                "path-used-by-a-file-and-a-symlink",
                manifest_with(&[file("y"), dir("a"), link("y")].join(",")),
                "invalid-manifest",
            ),
            (
                "file-beneath-a-file",
                manifest_with(&[file("a"), file("a/b")].join(",")),
                "invalid-manifest",
            ),
            (
                "file-beneath-a-symlink",
                manifest_with(&[link("a"), file("a/b")].join(",")),
                "invalid-manifest",
            ),
            (
                "dir-beneath-a-file",
                manifest_with(&[dir("a/b/c"), file("a")].join(",")),
                "invalid-manifest",
            ),
            (
                "beneath-a-file-with-a-path-between",
                manifest_with(&[file("a"), file("a-b"), file("a/c")].join(",")),
                "invalid-manifest",
            ),
            (
                "deep-beneath-a-symlink",
                manifest_with(&[dir("a"), link("a/b"), file("a/b/c/d")].join(",")),
                "invalid-manifest",
            ),
            (
                "two-signatures-by-one-key",
                manifest_with(&[signature('a'), signature('a')].join(",")),
                "invalid-manifest",
            ),
            (
                "signature-part-with-a-key-id",
                manifest_with(&signature('a').replacen(
                    r#"{"digest""#,
                    &format!(r#"{{"key_id":"{}","digest""#, "b".repeat(64)),
                    1,
                )),
                "invalid-json",
            ),
            (
                "signature-without-a-manifest-part",
                manifest_with(&signature('a').replace(&format!(r#","manifest":{}"#, part()), "")),
                "invalid-json",
            ),
            (
                "signature-without-a-header-part",
                manifest_with(&signature('a').replace(&format!(r#""header":{},"#, part()), "")),
                "invalid-json",
            ),
            (
                "signature-part-without-a-digest",
                manifest_with(&signature('a').replacen(
                    &format!(r#""digest":"{DIGEST_A}","#),
                    "",
                    1,
                )),
                "invalid-json",
            ),
            (
                "signature-part-without-a-signature",
                manifest_with(&signature('a').replacen(r#","sig":"AAAA""#, "", 1)),
                "invalid-json",
            ),
            (
                "signature-of-two-whole-envelopes",
                manifest_with(&format!(
                    r#"{{"type":"Signature","header":{},"manifest":{}}}"#,
                    envelope('a'),
                    envelope('a')
                )),
                "invalid-json",
            ),
            (
                "signature-with-a-path",
                manifest_with(&signature('a').replace(
                    r#""type":"Signature","#,
                    r#""type":"Signature","path":"x","#,
                )),
                "invalid-json",
            ),
            (
                "signature-part-is-a-string",
                manifest_with(&signature('a').replacen(&part(), r#""sig""#, 1)),
                "invalid-json",
            ),
            (
                "signature-part-with-an-unknown-field",
                manifest_with(
                    &signature('a').replace(r#""sig":"AAAA""#, r#""sig":"AAAA","cert":"x""#),
                ),
                "invalid-json",
            ),
            (
                "signature-with-an-unknown-field",
                manifest_with(&signature('a').replace(r#""v":1,"#, r#""v":1,"cert":"x","#)),
                "invalid-json",
            ),
            (
                "signature-without-a-version",
                manifest_with(&signature('a').replace(r#""v":1,"#, "")),
                "invalid-json",
            ),
            (
                "signature-version-is-a-string",
                manifest_with(&signature('a').replace(r#""v":1,"#, r#""v":"1","#)),
                "invalid-json",
            ),
            (
                "signature-of-another-version",
                manifest_with(&signature('a').replace(r#""v":1,"#, r#""v":2,"#)),
                "unsupported-version",
            ),
            (
                "signature-unknown-algorithm",
                manifest_with(&signature('a').replace("ed25519", "dsa")),
                "unknown-algorithm",
            ),
            (
                "signature-key-id-too-short",
                manifest_with(&signature('a').replace(&"a".repeat(64), "aaaa")),
                "invalid-key-id",
            ),
            (
                "signature-digest-not-a-digest",
                manifest_with(&signature('a').replace(DIGEST_A, "sha512:00")),
                "invalid-digest",
            ),
            (
                "signature-date-not-utc",
                manifest_with(
                    &signature('a').replace("2026-12-21T09:30:00Z", "2026-12-21T09:30:00+01:00"),
                ),
                "envelope",
            ),
            (
                "signature-not-base64",
                manifest_with(&signature('a').replace("AAAA", "!!!!")),
                "envelope",
            ),
            (
                "a-header-rule",
                manifest_with("").replace("1.2.3_20261221T093000Z", "1.2.3"),
                "invalid-header",
            ),
            (
                "unknown-field",
                manifest_with("").replace(r#""actions":[]"#, r#""actions":[],"payload":"x""#),
                "invalid-json",
            ),
        ] {
            case("manifest", name, json, bad(code));
        }
        out
    }

    vector_tests!("testdata/vectors/manifests.json", Layout::Lines);
}

mod signatures {
    use super::*;
    use orbital::{
        Error, Header, Manifest, Signature,
        opki::{
            Algorithm, Certificate, Domain, DomainTrust, PrivateKey, SigningKey, VerifyPolicy, ca,
        },
    };
    use std::collections::BTreeSet;
    use time::{Duration, OffsetDateTime, macros::datetime};

    /// Certificates start here; packages are signed a day later; the
    /// verifier's clock is a day after that.
    const ISSUED: OffsetDateTime = datetime!(2026-12-19 00:00:00 UTC);
    const SIGNED: OffsetDateTime = datetime!(2026-12-20 00:00:00 UTC);
    const NOW: OffsetDateTime = datetime!(2026-12-21 00:00:00 UTC);

    /// Verifying a signed `manifest`, or a `header` on its own with the
    /// signatures that came with it.
    #[derive(Clone, Debug, Serialize, Deserialize)]
    struct Case {
        name: String,
        kind: String,
        /// The manifest or the header, as JSON text.
        json: String,
        /// For `header`: the signatures, each as JSON text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signatures: Option<Vec<String>>,
        /// The trust snapshot for the publisher the verifier expects.
        trust: DomainTrust,
        #[serde(with = "time::serde::rfc3339")]
        now: OffsetDateTime,
        max_clock_skew_seconds: i64,
        expect: Expect,
    }

    #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
    struct Expect {
        /// `ok`, or an error code.
        result: String,
        /// For `no-valid-signature`: the code each signature failed with, in
        /// the order the signatures are written.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failures: Option<Vec<String>>,
    }

    impl Expect {
        fn of<T>(result: orbital::Result<T>) -> Expect {
            match result {
                Ok(_) => Expect {
                    result: "ok".to_string(),
                    failures: None,
                },
                Err(err) => Expect {
                    result: pelz::Code::code(&err).to_string(),
                    failures: match &err {
                        Error::NoValidSignature(failures) => {
                            Some(failures.iter().map(|e| e.code().to_string()).collect())
                        }
                        _ => None,
                    },
                },
            }
        }
    }

    impl Case {
        fn run(&self) -> Expect {
            let policy = VerifyPolicy {
                now: self.now,
                max_clock_skew: Duration::seconds(self.max_clock_skew_seconds),
                max_trust_age: None,
            };
            match self.kind.as_str() {
                "manifest" => Expect::of(
                    Manifest::from_json(self.json.as_bytes())
                        .and_then(|manifest| manifest.verify(&self.trust, &policy)),
                ),
                "header" => Expect::of((|| {
                    let header = Header::from_json(self.json.as_bytes())?;
                    let signatures = self
                        .signatures
                        .iter()
                        .flatten()
                        .map(|text| Signature::from_json(text.as_bytes()))
                        .collect::<orbital::Result<Vec<_>>>()?;
                    header.verify(&signatures, &self.trust, &policy)
                })()),
                other => panic!("unknown kind {other}"),
            }
        }
    }

    fn key(alg: Algorithm) -> PrivateKey {
        match alg {
            Algorithm::RsaSha256 => PrivateKey::generate_rsa(2048).unwrap(),
            alg => PrivateKey::generate(alg).unwrap(),
        }
    }

    /// A publisher's hierarchy: a root, an issuer and a signer.
    struct Publisher {
        domain: Domain,
        signer_key: PrivateKey,
        certs: Vec<Certificate>,
        root: Certificate,
    }

    impl Publisher {
        fn new(domain: &str, alg: Algorithm) -> Publisher {
            let domain: Domain = domain.parse().unwrap();
            let (root_key, issuer_key, signer_key) = (key(alg), key(alg), key(alg));
            let at = |name: &str| ca::Params::named(name).not_before(ISSUED);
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
            Publisher {
                domain,
                signer_key,
                certs: vec![root.clone(), issuer, signer],
                root,
            }
        }

        fn trust(&self) -> DomainTrust {
            DomainTrust {
                domain: self.domain.clone(),
                authority: self.domain.clone(),
                roots: BTreeSet::from([self.root.key_id()]),
                certs: self.certs.clone(),
                fetched_at: NOW - Duration::hours(1),
                expires_at: NOW + Duration::hours(1),
            }
        }
    }

    /// The manifest the cases sign: the header for `publisher` with a few actions.
    fn unsigned(publisher: &str) -> Manifest {
        let json = manifest_with(&[dir("bin"), file("bin/ops"), link("bin/orbital")].join(","))
            .replace("platform.engineering", publisher);
        Manifest::from_json(json.as_bytes()).unwrap()
    }

    fn signed(publisher: &str, keys: &[&PrivateKey], at: OffsetDateTime) -> Manifest {
        let mut manifest = unsigned(publisher);
        for key in keys {
            manifest.sign(*key, at).unwrap();
        }
        manifest
    }

    fn cases() -> Vec<Case> {
        let pel = Publisher::new("platform.engineering", Algorithm::Ed25519);
        let other = Publisher::new("other.example", Algorithm::Ed25519);
        let mut out = Vec::new();

        let mut manifest_case = |name: &str,
                                 json: String,
                                 trust: DomainTrust,
                                 result: &str,
                                 failures: Option<&[&str]>| {
            out.push(Case {
                name: name.to_string(),
                kind: "manifest".to_string(),
                json,
                signatures: None,
                trust,
                now: NOW,
                max_clock_skew_seconds: 300,
                expect: Expect {
                    result: result.to_string(),
                    failures: failures
                        .map(|codes| codes.iter().map(|code| code.to_string()).collect()),
                },
            });
        };

        let good = signed("platform.engineering", &[&pel.signer_key], SIGNED);
        let text = good.to_json();
        manifest_case("signed", text.clone(), pel.trust(), "ok", None);
        for (name, alg) in [
            ("signed-ecdsa-p256", Algorithm::EcdsaP256),
            ("signed-rsa-sha256", Algorithm::RsaSha256),
        ] {
            let publisher = Publisher::new("platform.engineering", alg);
            manifest_case(
                name,
                signed("platform.engineering", &[&publisher.signer_key], SIGNED).to_json(),
                publisher.trust(),
                "ok",
                None,
            );
        }
        manifest_case(
            "not-signed",
            unsigned("platform.engineering").to_json(),
            pel.trust(),
            "no-signature",
            None,
        );

        // what was signed is not what is there
        let mismatch: Option<&[&str]> = Some(&["digest-mismatch"]);
        manifest_case(
            "summary-changed",
            text.replace("Infrastructure as code", "Infrastructure as c0de"),
            pel.trust(),
            "no-valid-signature",
            mismatch,
        );
        manifest_case(
            "file-mode-changed",
            text.replace(r#""mode":"0644""#, r#""mode":"4755""#),
            pel.trust(),
            "no-valid-signature",
            mismatch,
        );
        manifest_case(
            "file-digest-changed",
            text.replacen(
                &format!(r#""digest":"{DIGEST_A}","offset""#),
                &format!(
                    r#""digest":"{}","offset""#,
                    DIGEST_A.replace("cf83", "cf84")
                ),
                1,
            ),
            pel.trust(),
            "no-valid-signature",
            mismatch,
        );
        manifest_case(
            "symlink-target-changed",
            text.replace("../lib/x", "/etc/passwd"),
            pel.trust(),
            "no-valid-signature",
            mismatch,
        );
        let (header, mut actions) = good.clone().into_parts();
        actions.push(orbital::Action::Dir(orbital::Dir {
            path: "etc".parse().unwrap(),
            owner: "root".parse().unwrap(),
            group: "admin".parse().unwrap(),
            mode: "0755".parse().unwrap(),
        }));
        manifest_case(
            "action-added",
            Manifest::new(header, actions).unwrap().to_json(),
            pel.trust(),
            "no-valid-signature",
            mismatch,
        );
        manifest_case(
            "action-removed",
            text.replace(&format!("{},", dir("bin")), ""),
            pel.trust(),
            "no-valid-signature",
            mismatch,
        );

        // the manifest's envelope is right and the header's is from another build
        let other_build = signed("platform.engineering", &[&pel.signer_key], SIGNED)
            .to_json()
            .replace("1.2.3_20261221T093000Z", "1.2.4_20261221T093000Z");
        let other_build = {
            let mut manifest = Manifest::from_json(other_build.as_bytes()).unwrap();
            manifest.sign(&pel.signer_key, SIGNED).unwrap();
            manifest
        };
        let borrowed = Signature::new(
            other_build.signatures().next().unwrap().header().clone(),
            good.signatures().next().unwrap().manifest().clone(),
        )
        .unwrap();
        let (header, mut actions) = good.clone().into_parts();
        actions.retain(|action| action.path().is_some());
        actions.push(orbital::Action::Signature(borrowed));
        manifest_case(
            "header-envelope-from-another-build",
            Manifest::new(header, actions).unwrap().to_json(),
            pel.trust(),
            "no-valid-signature",
            mismatch,
        );

        // who signed
        manifest_case(
            "signed-by-another-publisher",
            signed("platform.engineering", &[&other.signer_key], SIGNED).to_json(),
            pel.trust(),
            "no-valid-signature",
            Some(&["certificate-not-found"]),
        );
        manifest_case(
            "trust-for-another-publisher",
            text.clone(),
            other.trust(),
            "no-valid-signature",
            Some(&["trust-domain-mismatch"]),
        );
        manifest_case(
            "names-the-publisher-that-signed-it",
            signed("other.example", &[&other.signer_key], SIGNED).to_json(),
            other.trust(),
            "ok",
            None,
        );
        manifest_case(
            "names-another-publisher-than-signed-it",
            signed("platform.engineering", &[&other.signer_key], SIGNED).to_json(),
            other.trust(),
            "no-valid-signature",
            Some(&["trust-domain-mismatch"]),
        );
        let mut unlisted = pel.trust();
        unlisted.roots.clear();
        manifest_case(
            "root-not-listed",
            text.clone(),
            unlisted,
            "no-valid-signature",
            Some(&["root-not-listed"]),
        );

        // when
        manifest_case(
            "signed-in-the-future",
            signed(
                "platform.engineering",
                &[&pel.signer_key],
                NOW + Duration::hours(1),
            )
            .to_json(),
            pel.trust(),
            "no-valid-signature",
            Some(&["signed-in-future"]),
        );
        manifest_case(
            "signed-before-the-certificate",
            signed(
                "platform.engineering",
                &[&pel.signer_key],
                ISSUED - Duration::days(1),
            )
            .to_json(),
            pel.trust(),
            "no-valid-signature",
            Some(&["not-valid-at-signing"]),
        );
        let mut expired = pel.trust();
        expired.expires_at = NOW - Duration::seconds(1);
        manifest_case(
            "trust-expired",
            text.clone(),
            expired,
            "no-valid-signature",
            Some(&["trust-expired"]),
        );

        // several signatures: any one that verifies is enough
        manifest_case(
            "one-of-two-signatures-is-valid",
            signed(
                "platform.engineering",
                &[&other.signer_key, &pel.signer_key],
                SIGNED,
            )
            .to_json(),
            pel.trust(),
            "ok",
            None,
        );
        let stranger = key(Algorithm::Ed25519);
        manifest_case(
            "neither-of-two-signatures-is-valid",
            signed(
                "platform.engineering",
                &[&other.signer_key, &stranger],
                SIGNED,
            )
            .to_json(),
            pel.trust(),
            "no-valid-signature",
            Some(&["certificate-not-found", "certificate-not-found"]),
        );
        manifest_case(
            "a-rule-broken-before-any-signature-is-looked-at",
            text.replace(r#""path":"bin/ops""#, r#""path":"../ops""#),
            pel.trust(),
            "invalid-path",
            None,
        );

        // ---- a header on its own ----

        let mut header_case = |name: &str,
                               json: String,
                               signatures: Vec<String>,
                               trust: DomainTrust,
                               result: &str,
                               failures: Option<&[&str]>| {
            out.push(Case {
                name: name.to_string(),
                kind: "header".to_string(),
                json,
                signatures: Some(signatures),
                trust,
                now: NOW,
                max_clock_skew_seconds: 300,
                expect: Expect {
                    result: result.to_string(),
                    failures: failures
                        .map(|codes| codes.iter().map(|code| code.to_string()).collect()),
                },
            });
        };
        let header_json = good.header().to_json().unwrap();
        let signatures: Vec<String> = good.signatures().map(Signature::to_json).collect();
        header_case(
            "header-signed",
            header_json.clone(),
            signatures.clone(),
            pel.trust(),
            "ok",
            None,
        );
        header_case(
            "header-without-signatures",
            header_json.clone(),
            vec![],
            pel.trust(),
            "no-signature",
            None,
        );
        header_case(
            "header-changed",
            header_json.replace(r#""arch":"arm64""#, r#""arch":"all""#),
            signatures.clone(),
            pel.trust(),
            "no-valid-signature",
            mismatch,
        );
        header_case(
            "header-requirement-added",
            header_json.replace(
                r#""requirements":[]"#,
                r#""requirements":[{"name":"other.example/backdoor","method":"depends","operator":"ANY"}]"#,
            ),
            signatures.clone(),
            pel.trust(),
            "no-valid-signature",
            mismatch,
        );
        header_case(
            "header-with-the-signatures-of-another-build",
            header_json.clone(),
            other_build.signatures().map(Signature::to_json).collect(),
            pel.trust(),
            "no-valid-signature",
            mismatch,
        );
        // the manifest's envelope is never looked at for a header alone
        let half = Signature::new(
            good.signatures().next().unwrap().header().clone(),
            other_build.signatures().next().unwrap().manifest().clone(),
        )
        .unwrap();
        header_case(
            "header-with-only-its-own-envelope-right",
            header_json.clone(),
            vec![half.to_json()],
            pel.trust(),
            "ok",
            None,
        );
        header_case(
            "header-signature-is-not-a-signature",
            header_json,
            vec![dir("bin")],
            pel.trust(),
            "invalid-action",
            None,
        );
        out
    }

    // The keys are fresh on every run, so the committed file is compared by
    // name and outcome.
    vector_tests!(
        "testdata/vectors/signatures.json",
        Layout::Pretty,
        |on_disk: &[Case], built: &[Case]| {
            pelz::vectors::assert_current_by(VECTORS, on_disk, built, |case| {
                (case.name.clone(), case.expect.clone())
            })
        }
    );
}

/// Signing, beyond what the vectors hold.
mod signing {
    use super::*;
    use orbital::{
        Error, Manifest,
        opki::{Algorithm, PrivateKey, SigningKey},
    };
    use time::macros::datetime;

    #[test]
    fn signing_adds_one_signature_per_key_and_changes_nothing_else() {
        let json = manifest_with(&[file("bin/ops"), dir("bin")].join(","));
        let mut manifest = Manifest::from_json(json.as_bytes()).unwrap();
        let unsigned = manifest.signing_json();
        assert_eq!(manifest.to_json(), unsigned);

        let (first, second) = (
            PrivateKey::generate(Algorithm::Ed25519).unwrap(),
            PrivateKey::generate(Algorithm::Ed25519).unwrap(),
        );
        let at = datetime!(2026-12-20 00:00:00 UTC);
        manifest.sign(&first, at).unwrap();
        manifest
            .sign(&first, at + time::Duration::hours(1))
            .unwrap();
        assert_eq!(manifest.signatures().count(), 1, "one key, one signature");
        assert_eq!(
            manifest.signatures().next().unwrap().manifest().signed_at,
            at + time::Duration::hours(1),
            "the later signature replaced the earlier"
        );

        manifest.sign(&second, at).unwrap();
        let keys: Vec<_> = manifest.signatures().map(|s| s.key_id()).collect();
        assert_eq!(keys.len(), 2);
        assert!(keys[0] < keys[1], "signatures are in order of key id");
        assert!(keys.contains(&first.key_id()) && keys.contains(&second.key_id()));

        // what is signed has not moved, and the signed manifest reads back as itself
        assert_eq!(manifest.signing_json(), unsigned);
        assert_eq!(
            Manifest::from_json(manifest.to_json().as_bytes()).unwrap(),
            manifest
        );
        // the contents still come first
        assert!(manifest.actions()[..2].iter().all(|a| a.path().is_some()));
    }

    #[test]
    fn a_signature_has_one_key_and_one_time() {
        let key = |c: char| -> orbital::opki::Envelope {
            orbital::opki::Envelope::from_json(&envelope(c)).unwrap()
        };
        assert!(orbital::Signature::new(key('a'), key('a')).is_ok());
        let err = orbital::Signature::new(key('a'), key('b')).unwrap_err();
        assert!(matches!(err, Error::InvalidAction(_)), "{err}");
        // nor can its two parts be dated differently: the time is stated once
        let mut later = key('a');
        later.signed_at += time::Duration::seconds(1);
        let err = orbital::Signature::new(key('a'), later).unwrap_err();
        assert!(matches!(err, Error::InvalidAction(_)), "{err}");
    }
}
