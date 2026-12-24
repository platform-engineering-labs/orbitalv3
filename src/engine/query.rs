//! Finding packages by what they are: what their headers say of them.

use crate::Header;

/// One thing a header's metadata is to say: the value at a key of a
/// namespace is one of some values.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Tagged {
    namespace: String,
    key: String,
    values: Vec<String>,
}

/// What a package is asked to be, to be found. Every condition has to hold,
/// and a query with none matches every package.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    metadata: Vec<Tagged>,
    /// The texts to find, each in lower case.
    texts: Vec<String>,
}

impl Query {
    /// A query that matches every package.
    pub fn new() -> Query {
        Query::default()
    }

    /// And the header's metadata has, in `namespace` at `key`, one of
    /// `values`, exactly as written. A header without the namespace or the
    /// key does not match, and no value at all matches nothing.
    pub fn metadata(mut self, namespace: &str, key: &str, values: &[&str]) -> Query {
        self.metadata.push(Tagged {
            namespace: namespace.to_string(),
            key: key.to_string(),
            values: values.iter().map(ToString::to_string).collect(),
        });
        self
    }

    /// And `text` is in the package's name, written with its publisher, or
    /// in its summary or its description, whatever the case of the letters.
    pub fn text(mut self, text: &str) -> Query {
        self.texts.push(text.to_lowercase());
        self
    }

    /// Whether the package a header describes is what is asked for.
    pub fn matches(&self, header: &Header) -> bool {
        let tagged = self.metadata.iter().all(|wanted| {
            header
                .metadata
                .get(&wanted.namespace)
                .and_then(|keys| keys.get(&wanted.key))
                .is_some_and(|value| wanted.values.iter().any(|one| one == value))
        });
        if !tagged || self.texts.is_empty() {
            return tagged;
        }
        let said = [
            header.package_name().to_string().to_lowercase(),
            header.summary.to_lowercase(),
            header.description.to_lowercase(),
        ];
        self.texts
            .iter()
            .all(|text| said.iter().any(|part| part.contains(text)))
    }
}
