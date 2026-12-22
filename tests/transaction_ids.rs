//! The ids of transactions against the rules in `Design.md`.
//!
//! The cases are the cross-implementation test vectors. The text each one
//! expects was worked out apart from this implementation and the crate it
//! uses, from the layout alone. After changing the cases, regenerate the
//! file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(feature = "tree")]

mod common;

use orbital::tree::TransactionId;
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// `ok`, or an error code.
    result: String,
    /// For `ok`: the id as text, the time it holds in milliseconds since
    /// 1970, and its fifteen random bytes in hex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    millis: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    random: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// `make`: an id is made from `millis` and `random`. `parse`: `text` is
    /// read as one.
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    millis: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    random: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    expect: Outcome,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> [u8; 15] {
    let mut bytes = [0; 15];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).unwrap();
    }
    bytes
}

impl Case {
    fn run(&self) -> Outcome {
        let made = match self.kind.as_str() {
            "make" => {
                TransactionId::new(self.millis.unwrap(), unhex(self.random.as_deref().unwrap()))
            }
            "parse" => self.text.as_deref().unwrap().parse(),
            other => panic!("unknown kind {other}"),
        };
        match made {
            Ok(id) => Outcome {
                result: "ok".to_string(),
                text: Some(id.to_string()),
                millis: Some(id.millis()),
                random: Some(hex(&id.random())),
            },
            Err(error) => Outcome {
                result: pelz::Code::code(&error).to_string(),
                text: None,
                millis: None,
                random: None,
            },
        }
    }
}

const ZERO: &str = "000000000000000000000000000000";
const COUNT: &str = "0102030405060708090a0b0c0d0e0f";
const ONES: &str = "ffffffffffffffffffffffffffffff";
/// 2026-12-22T00:00:00Z.
const THEN: i64 = 1_797_897_600_000;
/// The last millisecond an id can hold: 2150-06-19T23:21:35.999Z.
const LAST: i64 = 5_694_967_295_999;

/// An id is made of a time and random bytes, and holds the time to 4 ms.
fn make(name: &str, millis: i64, random: &str, text: &str, holds: i64) -> Case {
    Case {
        name: name.to_string(),
        kind: "make".to_string(),
        millis: Some(millis),
        random: Some(random.to_string()),
        text: None,
        expect: Outcome {
            result: "ok".to_string(),
            text: Some(text.to_string()),
            millis: Some(holds),
            random: Some(random.to_string()),
        },
    }
}

fn parse(name: &str, text: &str, millis: i64, random: &str) -> Case {
    Case {
        name: name.to_string(),
        kind: "parse".to_string(),
        millis: None,
        random: None,
        text: Some(text.to_string()),
        expect: Outcome {
            result: "ok".to_string(),
            text: Some(text.to_string()),
            millis: Some(millis),
            random: Some(random.to_string()),
        },
    }
}

fn bad(mut case: Case) -> Case {
    case.expect = Outcome {
        result: "invalid-transaction-id".to_string(),
        text: None,
        millis: None,
        random: None,
    };
    case
}

fn cases() -> Vec<Case> {
    vec![
        make(
            "the-first-time",
            1_400_000_000_000,
            ZERO,
            "000000000000000000000000000",
            1_400_000_000_000,
        ),
        make(
            "the-first-second-and-every-random-bit",
            1_400_000_000_000,
            ONES,
            "0000001szWVIyZES2MJoAMUmjwV",
            1_400_000_000_000,
        ),
        make("a-time", THEN, COUNT, "3NnzQ7g1lKPBDW6SDpUWZGSOIGd", THEN),
        // 3 ms later is the same 4 ms, and so the same id
        make(
            "a-time-is-kept-to-4-ms",
            THEN + 3,
            COUNT,
            "3NnzQ7g1lKPBDW6SDpUWZGSOIGd",
            THEN,
        ),
        make(
            "the-next-4-ms",
            THEN + 4,
            COUNT,
            "3NnzQ7hukquUC5KuGBoKjcxB2D9",
            THEN + 4,
        ),
        make(
            "the-last-4-ms-of-a-second",
            THEN + 999,
            COUNT,
            "3NnzQFFsqs8OT193hT30Bc68oH9",
            THEN + 996,
        ),
        make(
            "the-last-time",
            LAST,
            ONES,
            "aWgEPTZhwdcloT2H1F9kxliFgLP",
            LAST - 3,
        ),
        bad(make(
            "before-the-first-time",
            1_399_999_999_999,
            ZERO,
            "",
            0,
        )),
        bad(make("after-the-last-time", LAST + 1, ZERO, "", 0)),
        bad(make("before-1970", -1, ZERO, "", 0)),
        // --- reading one ---
        parse("read", "3NnzQ7g1lKPBDW6SDpUWZGSOIGd", THEN, COUNT),
        parse(
            "read-the-first",
            "000000000000000000000000000",
            1_400_000_000_000,
            ZERO,
        ),
        parse(
            "read-the-last",
            "aWgEPTZhwdcloT2H1F9kxliFgLP",
            LAST - 3,
            ONES,
        ),
        parse(
            "read-the-last-4-ms-of-the-first-second",
            "000007Zr5XjDFV2bTdYTcLdkW0W",
            1_400_000_000_996,
            ZERO,
        ),
        bad(parse("empty", "", 0, "")),
        bad(parse("too-short", "3NnzQ7g1lKPBDW6SDpUWZGSOIG", 0, "")),
        bad(parse("too-long", "3NnzQ7g1lKPBDW6SDpUWZGSOIGdd", 0, "")),
        bad(parse(
            "a-character-that-is-not-base62",
            "3NnzQ7g1lKPBDW6SDpUWZGSOIG-",
            0,
            "",
        )),
        bad(parse("a-space", "3NnzQ7g1lKPBDW6SDpUWZGSOIG ", 0, "")),
        // 27 bytes, and not 27 letters and digits
        bad(parse(
            "a-letter-that-is-not-ascii",
            "3NnzQ7g1lKPBDW6SDpUWZGSOIé",
            0,
            "",
        )),
        // the fifth byte counts 4 ms in a second, and so is 249 at most
        bad(parse("a-250th-4-ms", "000007bk54EWE4H3VzsHmi8XFx2", 0, "")),
        // 20 bytes of ones, whose fifth byte is 255
        bad(parse(
            "the-largest-20-bytes",
            "aWgEPTl1tmebfsQzFP4bxwgy80V",
            0,
            "",
        )),
        bad(parse(
            "one-more-than-20-bytes-hold",
            "aWgEPTl1tmebfsQzFP4bxwgy80W",
            0,
            "",
        )),
        bad(parse(
            "the-largest-text",
            "zzzzzzzzzzzzzzzzzzzzzzzzzzz",
            0,
            "",
        )),
    ]
}

vector_tests!("testdata/vectors/transaction_ids.json", Layout::Pretty);

#[test]
fn ids_sort_in_the_order_of_their_times() {
    let random = unhex(ONES);
    let earlier = TransactionId::new(THEN, random).unwrap();
    let later = TransactionId::new(THEN + 4, unhex(ZERO)).unwrap();
    assert!(earlier < later);
    assert!(earlier.to_string() < later.to_string());
    assert!(earlier.as_bytes() < later.as_bytes());

    // one that is made now is of now
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let made = TransactionId::now();
    assert!((made.millis() - now).abs() < 5_000, "{made:?}");
    assert_ne!(made.random(), TransactionId::now().random());
    assert_eq!(made.to_string().parse::<TransactionId>().unwrap(), made);
}
