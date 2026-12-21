//! What the vector test files share.
//!
//! Each file builds its cases in code, with the expected result of each
//! written out by hand, and keeps a committed copy in `testdata/vectors`,
//! which is what orbital-go reads.

#![allow(dead_code)]

use serde::{Deserialize, Serialize};

/// The result of reading something: `"ok"` and the text it is written back as,
/// or an error code.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Parsed {
    pub result: String,
    /// For `ok`: the one way the value is written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl Parsed {
    pub fn ok(text: impl Into<String>) -> Parsed {
        Parsed {
            result: "ok".to_string(),
            text: Some(text.into()),
        }
    }

    pub fn err(code: &str) -> Parsed {
        Parsed {
            result: code.to_string(),
            text: None,
        }
    }

    /// What a parse gave: its text form, or its error's code.
    pub fn of<T: ToString>(result: orbital::Result<T>) -> Parsed {
        match result {
            Ok(value) => Parsed::ok(value.to_string()),
            Err(err) => Parsed::err(pelz::Code::code(&err)),
        }
    }
}

/// The three tests every vector file has, for a module with a `Case` that has
/// a `name`, an `expect` and a `run()`, and a `cases()`.
#[macro_export]
macro_rules! vector_tests {
    ($path:literal, $layout:expr) => {
        $crate::vector_tests!($path, $layout, |on_disk: &[Case], built: &[Case]| {
            pelz::vectors::assert_current(VECTORS, on_disk, built)
        });
    };
    ($path:literal, $layout:expr, $current:expr) => {
        const VECTORS: &str = $path;

        #[test]
        fn every_case_has_the_expected_outcome() {
            let cases = cases();
            pelz::vectors::assert_unique(cases.iter().map(|case| &case.name));
            for case in &cases {
                assert_eq!(case.run(), case.expect, "{}", case.name);
            }
        }

        #[test]
        fn vectors_on_disk() {
            let on_disk: Vec<Case> = pelz::vectors::load(VECTORS);
            for case in &on_disk {
                assert_eq!(case.run(), case.expect, "{}", case.name);
            }
            let current: fn(&[Case], &[Case]) = $current;
            current(&on_disk, &cases());
        }

        #[test]
        #[ignore = "rewrites the vector file"]
        fn regenerate_vectors() {
            let cases = cases();
            for case in &cases {
                assert_eq!(case.run(), case.expect, "{}", case.name);
            }
            pelz::vectors::write(VECTORS, &cases, $layout);
        }
    };
}
