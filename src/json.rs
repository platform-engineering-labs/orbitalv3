//! JSON, read strictly and written one way.
//!
//! Headers and manifests are signed as JSON, so both ends must agree on every
//! byte. This is a small reader and writer that do exactly what `Design.md`
//! says and nothing else, written so that the Go implementation can be the
//! same code in another language.

use crate::{Error, Result};

/// How many levels of values there may be, the outermost being the first. A
/// manifest needs five.
const MAX_DEPTH: usize = 16;

/// A JSON value as it was written.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    /// The number's text. It is only interpreted by whoever reads the field.
    Number(String),
    String(String),
    Array(Vec<Value>),
    /// The fields in the order they were written. No name appears twice.
    Object(Vec<(String, Value)>),
}

impl Value {
    fn kind(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "a boolean",
            Value::Number(_) => "a number",
            Value::String(_) => "a string",
            Value::Array(_) => "an array",
            Value::Object(_) => "an object",
        }
    }
}

fn bad<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::InvalidJson(message.into()))
}

/// Parse one JSON value, with nothing after it but whitespace.
pub(crate) fn parse(text: &[u8]) -> Result<Value> {
    let Ok(text) = std::str::from_utf8(text) else {
        return bad("the text is not valid UTF-8");
    };
    let mut parser = Parser {
        text: text.as_bytes(),
        at: 0,
    };
    parser.whitespace();
    let value = parser.value(0)?;
    parser.whitespace();
    if parser.at != parser.text.len() {
        return bad(format!("unexpected text at byte {}", parser.at));
    }
    Ok(value)
}

struct Parser<'a> {
    /// Valid UTF-8.
    text: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn whitespace(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.at += 1;
        }
    }

    fn fail<T>(&self, what: &str) -> Result<T> {
        bad(format!("{what} at byte {}", self.at))
    }

    fn literal(&mut self, word: &str, value: Value) -> Result<Value> {
        if self.text[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            self.fail("unexpected text")
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value> {
        if depth >= MAX_DEPTH {
            return self.fail("nested too deeply");
        }
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => Ok(Value::String(self.string()?)),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'n') => self.literal("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => self.fail("unexpected text"),
            None => self.fail("unexpected end of input"),
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value> {
        self.at += 1; // {
        let mut fields: Vec<(String, Value)> = Vec::new();
        self.whitespace();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(Value::Object(fields));
        }
        loop {
            self.whitespace();
            if self.peek() != Some(b'"') {
                return self.fail("expected a field name");
            }
            let name = self.string()?;
            if fields.iter().any(|(seen, _)| *seen == name) {
                return bad(format!("duplicate field {name:?}"));
            }
            self.whitespace();
            if self.peek() != Some(b':') {
                return self.fail("expected ':'");
            }
            self.at += 1;
            self.whitespace();
            let value = self.value(depth + 1)?;
            fields.push((name, value));
            self.whitespace();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Value::Object(fields));
                }
                _ => return self.fail("expected ',' or '}'"),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value> {
        self.at += 1; // [
        let mut items = Vec::new();
        self.whitespace();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Value::Array(items));
        }
        loop {
            self.whitespace();
            items.push(self.value(depth + 1)?);
            self.whitespace();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Value::Array(items));
                }
                _ => return self.fail("expected ',' or ']'"),
            }
        }
    }

    fn number(&mut self) -> Result<Value> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek() {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => self.digits(),
            _ => return self.fail("expected a digit"),
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return self.fail("expected a digit");
            }
            self.digits();
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.at += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.at += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return self.fail("expected a digit");
            }
            self.digits();
        }
        let text = std::str::from_utf8(&self.text[start..self.at]).expect("ASCII");
        Ok(Value::Number(text.to_string()))
    }

    fn digits(&mut self) {
        while let Some(b'0'..=b'9') = self.peek() {
            self.at += 1;
        }
    }

    fn string(&mut self) -> Result<String> {
        self.at += 1; // "
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(byte) = self.peek() else {
                return self.fail("unexpected end of input in a string");
            };
            self.at += 1;
            match byte {
                b'"' => break,
                b'\\' => {
                    let Some(escape) = self.peek() else {
                        return self.fail("unexpected end of input in a string");
                    };
                    self.at += 1;
                    let ch = match escape {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => self.unicode_escape()?,
                        _ => return self.fail("unknown escape sequence"),
                    };
                    out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                }
                0x00..=0x1f => return self.fail("unescaped control character in a string"),
                _ => out.push(byte),
            }
        }
        // whole characters were copied from valid UTF-8, and escapes encoded as UTF-8
        Ok(String::from_utf8(out).expect("UTF-8"))
    }

    /// The character of a `\uXXXX` escape, or of a pair of them that make a
    /// surrogate pair. The `\u` has been read.
    fn unicode_escape(&mut self) -> Result<char> {
        let first = self.hex4()?;
        let code = match first {
            0xD800..=0xDBFF => {
                if !self.text[self.at..].starts_with(b"\\u") {
                    return self.fail("unpaired surrogate in a \\u escape");
                }
                self.at += 2;
                let second = self.hex4()?;
                if !(0xDC00..=0xDFFF).contains(&second) {
                    return self.fail("unpaired surrogate in a \\u escape");
                }
                0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
            }
            0xDC00..=0xDFFF => return self.fail("unpaired surrogate in a \\u escape"),
            other => other,
        };
        match char::from_u32(code) {
            Some(ch) => Ok(ch),
            None => self.fail("\\u escape is not a valid character"),
        }
    }

    fn hex4(&mut self) -> Result<u32> {
        let mut code = 0u32;
        for _ in 0..4 {
            let digit = match self.peek() {
                Some(b @ b'0'..=b'9') => b - b'0',
                Some(b @ b'a'..=b'f') => b - b'a' + 10,
                Some(b @ b'A'..=b'F') => b - b'A' + 10,
                _ => return self.fail("expected four hex digits"),
            };
            self.at += 1;
            code = code << 4 | u32::from(digit);
        }
        Ok(code)
    }
}

/// The fields of an object, read one by one by name. Reading every field and
/// then calling [`Fields::finish`] rejects any that nobody asked for.
pub(crate) struct Fields {
    /// What the object is, for messages.
    what: &'static str,
    fields: Vec<(String, Option<Value>)>,
}

impl Fields {
    pub(crate) fn new(value: Value, what: &'static str) -> Result<Fields> {
        match value {
            Value::Object(fields) => Ok(Fields {
                what,
                fields: fields
                    .into_iter()
                    .map(|(name, value)| (name, Some(value)))
                    .collect(),
            }),
            other => bad(format!("{what} must be an object, found {}", other.kind())),
        }
    }

    /// Take a field's value, if the field is there.
    pub(crate) fn take(&mut self, name: &str) -> Option<Value> {
        self.fields
            .iter_mut()
            .find(|(field, _)| field == name)
            .and_then(|(_, value)| value.take())
    }

    fn required(&mut self, name: &str) -> Result<Value> {
        match self.take(name) {
            Some(value) => Ok(value),
            None => bad(format!("{} is missing the field {name:?}", self.what)),
        }
    }

    pub(crate) fn string(&mut self, name: &str) -> Result<String> {
        let value = self.required(name)?;
        self.as_string(name, value)
    }

    pub(crate) fn optional_string(&mut self, name: &str) -> Result<Option<String>> {
        match self.take(name) {
            Some(value) => self.as_string(name, value).map(Some),
            None => Ok(None),
        }
    }

    fn as_string(&self, name: &str, value: Value) -> Result<String> {
        match value {
            Value::String(text) => Ok(text),
            other => bad(format!(
                "the field {:?} of {} must be a string, found {}",
                name,
                self.what,
                other.kind()
            )),
        }
    }

    /// A whole number, written as digits only.
    pub(crate) fn u64(&mut self, name: &str) -> Result<u64> {
        let what = self.what;
        let wrong = |found: &str| {
            bad(format!(
                "the field {name:?} of {what} must be an unsigned 64-bit integer, found {found}"
            ))
        };
        match self.required(name)? {
            Value::Number(text) => {
                if !text.bytes().all(|b| b.is_ascii_digit()) {
                    return wrong(&text);
                }
                match text.parse() {
                    Ok(number) => Ok(number),
                    Err(_) => wrong(&text),
                }
            }
            other => wrong(other.kind()),
        }
    }

    pub(crate) fn array(&mut self, name: &str) -> Result<Vec<Value>> {
        match self.required(name)? {
            Value::Array(items) => Ok(items),
            other => bad(format!(
                "the field {:?} of {} must be an array, found {}",
                name,
                self.what,
                other.kind()
            )),
        }
    }

    pub(crate) fn object(&mut self, name: &str) -> Result<Vec<(String, Value)>> {
        match self.required(name)? {
            Value::Object(fields) => Ok(fields),
            other => bad(format!(
                "the field {:?} of {} must be an object, found {}",
                name,
                self.what,
                other.kind()
            )),
        }
    }

    /// Reject any field that was not read.
    pub(crate) fn finish(self) -> Result<()> {
        match self.fields.iter().find(|(_, value)| value.is_some()) {
            Some((name, _)) => bad(format!("{} has an unknown field {name:?}", self.what)),
            None => Ok(()),
        }
    }
}

/// Write a string as JSON.
pub(crate) fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0'..='\u{1f}' => out.push_str(&format!("\\u{:04x}", ch as u32)),
            _ => out.push(ch),
        }
    }
    out.push('"');
}

/// Writes one object: its fields in the order they are added.
pub(crate) struct ObjectWriter<'a> {
    out: &'a mut String,
    first: bool,
}

impl<'a> ObjectWriter<'a> {
    pub(crate) fn new(out: &'a mut String) -> ObjectWriter<'a> {
        out.push('{');
        ObjectWriter { out, first: true }
    }

    /// Start a field and return where its value is written.
    pub(crate) fn field(&mut self, name: &str) -> &mut String {
        if !self.first {
            self.out.push(',');
        }
        self.first = false;
        write_string(self.out, name);
        self.out.push(':');
        self.out
    }

    pub(crate) fn string(&mut self, name: &str, value: &str) {
        let out = self.field(name);
        write_string(out, value);
    }

    pub(crate) fn number(&mut self, name: &str, value: u64) {
        let out = self.field(name);
        out.push_str(&value.to_string());
    }

    pub(crate) fn end(self) {
        self.out.push('}');
    }
}

/// Write an array: `item` writes each element.
pub(crate) fn write_array<T>(
    out: &mut String,
    items: impl IntoIterator<Item = T>,
    mut item: impl FnMut(&mut String, T),
) {
    out.push('[');
    for (index, value) in items.into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        item(out, value);
    }
    out.push(']');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_have_one_spelling() {
        let mut out = String::new();
        write_string(
            &mut out,
            "a\"b\\c/\u{8}\u{c}\n\r\t\u{1}\u{1f}é<&>\u{2028}😀",
        );
        assert_eq!(
            out,
            "\"a\\\"b\\\\c/\\b\\f\\n\\r\\t\\u0001\\u001fé<&>\u{2028}😀\""
        );
    }

    #[test]
    fn reads_every_escape() {
        let value = parse(br#""\"\\\/\b\f\n\r\t\u00e9\uD83D\uDE00""#).unwrap();
        assert_eq!(value, Value::String("\"\\/\u{8}\u{c}\n\r\té😀".to_string()));
    }

    #[test]
    fn rejects() {
        for text in [
            "",
            "{",
            "{} {}",
            "{\"a\":1,}",
            "[1,]",
            "{\"a\":1,\"a\":2}",
            "01",
            "1.",
            "+1",
            ".5",
            "\"\\ud800\"",
            "\"\\udc00\"",
            "\"\\ud800\\u0041\"",
            "\"\\x\"",
            "\"a\nb\"",
            "'a'",
            "nul",
            "\u{feff}{}",
        ] {
            assert!(parse(text.as_bytes()).is_err(), "{text:?}");
        }
        assert!(parse(b"\"\xff\"").is_err());
        let nested = |levels: usize| "[".repeat(levels) + &"]".repeat(levels);
        assert!(parse(nested(MAX_DEPTH).as_bytes()).is_ok());
        assert!(parse(nested(MAX_DEPTH + 1).as_bytes()).is_err());
    }

    #[test]
    fn numbers_keep_their_text() {
        assert_eq!(parse(b" 1.0e2 ").unwrap(), Value::Number("1.0e2".into()));
        let mut fields = Fields::new(
            parse(br#"{"a":1.0,"b":18446744073709551616,"c":7}"#).unwrap(),
            "it",
        )
        .unwrap();
        assert!(fields.u64("a").is_err());
        assert!(fields.u64("b").is_err());
        assert_eq!(fields.u64("c").unwrap(), 7);
        fields.finish().unwrap();
    }
}
