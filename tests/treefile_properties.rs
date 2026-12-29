//! What is written for a Treefile's properties: the module that asks what
//! they are, and the module that amends the Treefile with their values.
//!
//! The cases are the cross-implementation test vectors. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(all(feature = "engine", unix))]

mod common;

use orbital::engine::{Property, PropertyKind, amending_module, asking_module, module_uri};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A property, as a Treefile says it: the name it is given by, the member
/// it is, and what a value of it is written as.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Declared {
    name: String,
    member: String,
    /// `String`, `Int`, `Float`, `Boolean` or `unknown`.
    kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// `ok`, or the code of the error.
    result: String,
    /// What was written, where something was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// - `uri`: the URI of the file whose whole path is `path`.
    /// - `ask`: the module that asks the Treefile at the URI `path` what
    ///   its properties are.
    /// - `amend`: the module that amends the Treefile at the URI `path`
    ///   with `values` for its `properties`.
    kind: String,
    path: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    properties: Vec<Declared>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    values: BTreeMap<String, String>,
    expect: Outcome,
}

impl Case {
    fn run(&self) -> Outcome {
        let ok = |text: String| Outcome {
            result: "ok".to_string(),
            text: Some(text),
        };
        match self.kind.as_str() {
            "uri" => ok(module_uri(&self.path)),
            "ask" => ok(asking_module(&self.path)),
            "amend" => {
                let properties: Vec<Property> = self
                    .properties
                    .iter()
                    .map(|one| Property {
                        name: one.name.clone(),
                        member: one.member.clone(),
                        kind: match one.kind.as_str() {
                            "String" => PropertyKind::String,
                            "Int" => PropertyKind::Int,
                            "Float" => PropertyKind::Float,
                            "Boolean" => PropertyKind::Boolean,
                            _ => PropertyKind::Unknown,
                        },
                        default: None,
                        sensitive: false,
                        about: None,
                    })
                    .collect();
                match amending_module(&self.path, &properties, &self.values) {
                    Ok(text) => ok(text),
                    Err(error) => Outcome {
                        result: pelz::Code::code(&error).to_string(),
                        text: None,
                    },
                }
            }
            other => panic!("unknown kind {other}"),
        }
    }
}

// --- writing a case ---

const URI: &str = "file:///srv/Treefile";

fn written(name: &str, kind: &str, path: &str, text: &str) -> Case {
    Case {
        name: name.to_string(),
        kind: kind.to_string(),
        path: path.to_string(),
        properties: Vec::new(),
        values: BTreeMap::new(),
        expect: Outcome {
            result: "ok".to_string(),
            text: Some(text.to_string()),
        },
    }
}

/// A case of amending: properties as `name:Kind`, or `name=member:Kind`
/// where the member is named otherwise, and values as `name=value`. `lines`
/// is what is written between the braces, or the code of an error.
fn amend(
    name: &str,
    properties: &[&str],
    values: &[(&str, &str)],
    lines: Result<&[&str], &str>,
) -> Case {
    let properties = properties
        .iter()
        .map(|short| {
            let (names, kind) = short.rsplit_once(':').unwrap();
            let (name, member) = names.split_once('=').unwrap_or((names, names));
            Declared {
                name: name.to_string(),
                member: member.to_string(),
                kind: kind.to_string(),
            }
        })
        .collect();
    let expect = match lines {
        Ok(lines) => Outcome {
            result: "ok".to_string(),
            text: Some(format!(
                "amends \"{URI}\"\n\nproperties {{\n{}}}\n",
                lines
                    .iter()
                    .map(|line| format!("  {line}\n"))
                    .collect::<String>()
            )),
        },
        Err(code) => Outcome {
            result: code.to_string(),
            text: None,
        },
    };
    Case {
        name: name.to_string(),
        kind: "amend".to_string(),
        path: URI.to_string(),
        properties,
        values: values
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        expect,
    }
}

fn cases() -> Vec<Case> {
    let bad = Err("invalid-treefile");
    vec![
        written(
            "uri",
            "uri",
            "/srv/trees/Treefile",
            "file:///srv/trees/Treefile",
        ),
        // what is no letter, digit or one of /-_.~ is written by its bytes
        written(
            "uri-of-a-path-with-spaces-and-more",
            "uri",
            "/Users/a b/été #1/Tree%file?",
            "file:///Users/a%20b/%C3%A9t%C3%A9%20%231/Tree%25file%3F",
        ),
        written(
            "ask",
            "ask",
            URI,
            "import \"pkl:reflect\"\nimport \"file:///srv/Treefile\" as t\n\nproperties = if (t.toMap().getOrNull(\"properties\") == null) new Mapping {} else t.described(reflect.Class(t.Props))\n",
        ),
        // each as its type is written, in the order of the names, by the
        // member it is
        amend(
            "each-as-its-type-is-written",
            &[
                "channel:String",
                "formae-version=formaeVersion:String",
                "plugins:Boolean",
                "history:Int",
                "ratio:Float",
            ],
            &[
                ("history", "9"),
                ("channel", "beta"),
                ("plugins", "false"),
                ("formae-version", "0.86.2"),
                ("ratio", "0.5"),
            ],
            Ok(&[
                "channel = \"beta\"",
                "formaeVersion = \"0.86.2\"",
                "history = 9",
                "plugins = false",
                "ratio = 0.5",
            ]),
        ),
        // a string is a string, whatever is in it
        amend(
            "a-string-is-written-as-a-string",
            &["a:String", "b:String", "c:String", "d:String", "e:String"],
            &[
                ("a", "123"),
                ("b", "true"),
                ("c", "say \"hi\" \\(1 + 1) C:\\dir"),
                ("d", "one\ntwo\ttab\rreturn"),
                ("e", ""),
            ],
            Ok(&[
                "a = \"123\"",
                "b = \"true\"",
                "c = \"say \\\"hi\\\" \\\\(1 + 1) C:\\\\dir\"",
                "d = \"one\\ntwo\\ttab\\rreturn\"",
                "e = \"\"",
            ]),
        ),
        amend(
            "a-control-character-is-written-by-its-number",
            &["a:String"],
            &[("a", "bell\u{7}null\u{0}")],
            Ok(&["a = \"bell\\u{7}null\\u{0}\""]),
        ),
        // numbers are written as they are read, and no other way
        amend(
            "numbers",
            &[
                "a:Int", "b:Int", "c:Float", "d:Float", "e:Float", "f:Float", "g:Float", "h:Int",
            ],
            &[
                ("a", "-7"),
                ("b", "007"),
                ("c", "3"),
                ("d", "-0.25"),
                ("e", "1e3"),
                ("f", "1E21"),
                ("g", "25e-9"),
                ("h", "-0"),
            ],
            Ok(&[
                "a = -7",
                "b = 7",
                "c = 3.0",
                "d = -0.25",
                "e = 1000.0",
                "f = 1000000000000000000000.0",
                "g = 0.000000025",
                "h = 0",
            ]),
        ),
        // a number is digits, a fraction and an exponent, and nothing else
        amend("an-integer-with-a-plus", &["n:Int"], &[("n", "+4")], bad),
        amend("an-integer-with-spaces", &["n:Int"], &[("n", " 4")], bad),
        amend(
            "an-integer-in-hexadecimal",
            &["n:Int"],
            &[("n", "0x10")],
            bad,
        ),
        amend(
            "an-integer-with-separators",
            &["n:Int"],
            &[("n", "1_000")],
            bad,
        ),
        amend(
            "a-number-with-no-digit-before-the-point",
            &["n:Float"],
            &[("n", ".5")],
            bad,
        ),
        amend(
            "a-number-with-no-digit-after-the-point",
            &["n:Float"],
            &[("n", "5.")],
            bad,
        ),
        amend(
            "a-number-in-hexadecimal",
            &["n:Float"],
            &[("n", "0x1p-2")],
            bad,
        ),
        amend(
            "a-number-too-great-to-be-one",
            &["n:Float"],
            &[("n", "1e999")],
            bad,
        ),
        // nothing that is given is evaluated
        amend(
            "an-integer-that-is-not-one",
            &["n:Int"],
            &[("n", "1 + 1")],
            bad,
        ),
        amend(
            "an-integer-with-a-fraction",
            &["n:Int"],
            &[("n", "1.5")],
            bad,
        ),
        amend(
            "an-integer-that-is-too-great",
            &["n:Int"],
            &[("n", "9223372036854775808")],
            bad,
        ),
        amend("an-integer-that-is-nothing", &["n:Int"], &[("n", "")], bad),
        amend(
            "a-number-that-is-not-one",
            &["n:Float"],
            &[("n", "read(\"env:HOME\")")],
            bad,
        ),
        amend(
            "a-number-that-is-not-finite",
            &["n:Float"],
            &[("n", "inf")],
            bad,
        ),
        amend(
            "a-number-that-is-no-number",
            &["n:Float"],
            &[("n", "NaN")],
            bad,
        ),
        amend(
            "a-boolean-that-is-not-one",
            &["b:Boolean"],
            &[("b", "yes")],
            bad,
        ),
        amend(
            "a-boolean-in-capitals",
            &["b:Boolean"],
            &[("b", "True")],
            bad,
        ),
        // where what it is written as is not told, it is told by the value
        amend(
            "what-is-not-told-is-told-by-the-value",
            &[
                "a:unknown",
                "b:unknown",
                "c:unknown",
                "d:unknown",
                "e:unknown",
            ],
            &[
                ("a", "42"),
                ("b", "true"),
                ("c", "0.5"),
                ("d", "beta"),
                ("e", "1 + 1"),
            ],
            Ok(&[
                "a = 42",
                "b = true",
                "c = 0.5",
                "d = \"beta\"",
                "e = \"1 + 1\"",
            ]),
        ),
        amend(
            "a-name-that-is-no-property",
            &["channel:String"],
            &[("chanel", "beta")],
            bad,
        ),
        amend(
            "a-value-for-a-treefile-that-takes-none",
            &[],
            &[("channel", "beta")],
            bad,
        ),
        amend("no-values", &["channel:String"], &[], Ok(&[])),
    ]
}

vector_tests!("testdata/vectors/treefile_properties.json", Layout::Pretty);
