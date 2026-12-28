//! What is to be done about an error is said by its code, and is the same
//! in orbital-go: both are held to `testdata/vectors/hints.json`.

use orbital::{Error, hint_of};
use std::collections::BTreeMap;

#[derive(serde::Deserialize)]
struct Hints {
    hints: BTreeMap<String, String>,
}

fn hints() -> BTreeMap<String, String> {
    let text = include_str!("../testdata/vectors/hints.json");
    serde_json::from_str::<Hints>(text).unwrap().hints
}

#[test]
fn each_code_that_has_a_hint_has_the_one_that_is_written() {
    let hints = hints();
    assert!(hints.len() >= 7);
    for (code, hint) in &hints {
        assert_eq!(hint_of(code), Some(hint.as_str()), "{code}");
        // a clause, as a message is: no capital, and no full stop
        assert!(hint.starts_with(|c: char| c.is_lowercase()), "{hint}");
        assert!(!hint.ends_with('.'), "{hint}");
    }
    // and a code that is not written has none
    for code in [
        "invalid-name",
        "no-such-package",
        "clash",
        "io",
        "none-such",
    ] {
        assert_eq!(hint_of(code), None, "{code}");
    }
}

#[test]
fn an_error_says_what_went_wrong_and_its_hint_what_to_do() {
    let frozen = Error::Frozen("a.example/app".to_string());
    assert_eq!(frozen.to_string(), "a.example/app is frozen");
    assert_eq!(frozen.hint(), Some("thaw it before changing it"));
    let unfinished = Error::UnfinishedTransaction("3O7".to_string());
    assert_eq!(unfinished.to_string(), "transaction 3O7 is unfinished");
    assert!(unfinished.hint().is_some());
    // one whose kind has nothing to be done about it has none
    assert_eq!(
        Error::NotInstalled("a.example/app".to_string()).hint(),
        None
    );
}
