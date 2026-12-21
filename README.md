# orbitalv3

The Rust rewrite of [Orbital](https://github.com/platform-engineering-labs/orbital), a
developer-friendly packaging system: signed archives and metadata, S3 bucket repositories, and public
keys distributed through DNS.

This repository will be renamed. It builds on [osat](https://github.com/platform-engineering-labs/osat)
for dependency resolution and [opki](https://github.com/platform-engineering-labs/opki) for signing
and verification. [orbital-go](https://github.com/platform-engineering-labs/orbital-go) is the Go port
of the library side.

- [Design.md](Design.md) holds the rules, tightly enough that the Go implementation behaves the
  same.
- [testdata/vectors](testdata/vectors) holds the cases both implementations have to agree on.
- [docs/Plan.md](docs/Plan.md) lays out the work as layers.

## Status

Orbital is being built a layer at a time, each in Rust and then in Go. The first is done: the
model. There is no command line yet, and nothing that reads a file or the network.

| Layer | What it is | |
|---|---|---|
| 1 | Model: names, versions, requirements, platforms, headers, manifests, actions, signatures | done |
| 2 | opki additions: the trust discovery and bootstrap records | |
| 3 | Archive: the `.opkg` format | |
| 4 | Solve: dependency resolution on osat | |
| 5 | Repository: metadata, channels, fetch and publish | |
| 6 | Tree: state, trust, transactions | |
| 7 | Engine: the embedding API | |
| 8 | Command line, bootstrap, migration | |

## The model

```rust
use orbital::{Manifest, Request, Requirement};

// what a person types, before the publisher of `formae` is known
let request: Request = "formae@1.2.3".parse()?;
assert!(request.reference.publisher.is_none());

// the same once it is
let requirement: Requirement = request.requirement("platform.engineering/formae".parse()?);
assert!(requirement.is_met_by(&"1.2.3_20261221T093000Z".parse()?));

// a manifest is read strictly and written one way, which is what is signed
let manifest = Manifest::from_json(&std::fs::read("manifest.json")?)?;
let verified = manifest.verify(&trust, &VerifyPolicy::at(OffsetDateTime::now_utc()))?;
```

- **A package is named with its publisher,** `platform.engineering/formae`, so two publishers can
  each have a package of the same name. The publisher is the domain whose keys sign it.
- **A version is a semantic version and, for a build, the time it was built:**
  `1.2.3_20261221T093000Z`. A requirement on `1.2.3` stands for every build of that release.
- **A manifest has exactly one written form,** and that form is what is signed. Reading accepts any
  JSON that says the same thing and rejects everything else: an unknown field, a field given twice,
  a path that leaves the tree.
- **A package carries two signatures from its publisher:** one over the header and one over the
  whole manifest. So a header can be trusted on its own, wherever it is found.
- **Verifying shows that the publisher the header names made the package.** Whether to accept that
  publisher is the caller's question.

The model does no I/O: signing takes a key and a time, and verifying takes the publisher's trust
snapshot from opki and a clock.

## Use

Orbital is not released yet, and will not be until every layer is done. Until then, depend on a
commit:

```toml
[dependencies]
orbital = { git = "https://github.com/platform-engineering-labs/orbitalv3", rev = "<commit>" }
```

opki needs a C compiler and CMake to build, for its cryptography.

## Test vectors

The vectors are generated from the same cases the tests run, with the expected result of each
written out by hand. After changing the cases:

```
cargo test -- --ignored regenerate_vectors
```

Then copy the files to orbital-go, whose interop workflow fails until the two copies are the same.
The signature vectors hold keys made fresh on each run, so regenerating rewrites that file whether
or not anything changed.

## Development

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## License

Apache-2.0. See [LICENSE](LICENSE).
