//! The id of a transaction: a KSUID that says when to 4 ms.

use crate::{Error, Result};
use std::{fmt, str::FromStr};
use svix_ksuid::{KsuidLike, KsuidMs};

/// The id of a transaction.
///
/// It is 20 bytes: the seconds since 2014-05-13T16:53:20Z in four, the
/// milliseconds of that second divided by 4 in one, and fifteen that are
/// random. As text it is 27 characters of base62, and ids sort, as bytes and
/// as text, in the order of their times.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TransactionId([u8; 20]);

/// The seconds since 1970 at which the time of an id starts.
const EPOCH: i64 = 1_400_000_000;

impl TransactionId {
    /// The id of a transaction that starts now.
    pub fn now() -> TransactionId {
        TransactionId(*KsuidMs::from_millis(None, None).bytes())
    }

    /// The id for a time, in milliseconds since 1970, and fifteen bytes that
    /// are random.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidTransactionId`] for a time that an id cannot hold:
    /// before 2014-05-13T16:53:20Z, or after 2150-06-19T23:21:35.999Z.
    pub fn new(millis: i64, random: [u8; 15]) -> Result<TransactionId> {
        let seconds = millis.div_euclid(1_000) - EPOCH;
        if !(0..=i64::from(u32::MAX)).contains(&seconds) {
            return Err(Error::InvalidTransactionId(
                millis.to_string(),
                "time is outside the range an id can represent",
            ));
        }
        Ok(TransactionId(
            *KsuidMs::from_millis(Some(millis), Some(&random)).bytes(),
        ))
    }

    pub fn as_bytes(&self) -> &[u8; 20] {
        &self.0
    }

    /// When the transaction started, in milliseconds since 1970, to the 4 ms
    /// that an id keeps.
    pub fn millis(&self) -> i64 {
        let seconds = i64::from(u32::from_be_bytes([
            self.0[0], self.0[1], self.0[2], self.0[3],
        ]));
        (seconds + EPOCH) * 1_000 + i64::from(self.0[4]) * 4
    }

    /// The fifteen bytes that are random.
    pub fn random(&self) -> [u8; 15] {
        let mut random = [0; 15];
        random.copy_from_slice(&self.0[5..]);
        random
    }
}

impl fmt::Display for TransactionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&KsuidMs::from_bytes(self.0).to_base62())
    }
}

impl fmt::Debug for TransactionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TransactionId({self})")
    }
}

impl FromStr for TransactionId {
    type Err = Error;

    fn from_str(text: &str) -> Result<TransactionId> {
        let bad = |why| Error::InvalidTransactionId(text.to_string(), why);
        if text.len() != 27 {
            return Err(bad("must be 27 characters"));
        }
        if !text.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(bad("must contain only ASCII letters and digits"));
        }
        let id =
            KsuidMs::from_base62(text).map_err(|_| bad("value exceeds the largest possible id"))?;
        // the fifth byte is a count of 4 ms in a second
        if id.bytes()[4] > 249 {
            return Err(bad("its time field is out of range"));
        }
        Ok(TransactionId(*id.bytes()))
    }
}
