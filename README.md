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

Orbital is being built a layer at a time, each in Rust and then in Go. The model is done in both.
The first five layers are done, here and in Go. There is no command line yet.

| Layer | What it is | |
|---|---|---|
| 1 | Model: names, versions, requirements, platforms, headers, manifests, actions, signatures | done |
| 2 | opki additions: the repository and signature records | done, in opki 0.2.0 |
| 3 | Archive: the `.opkg` format, building from an Opkgfile, signing | done |
| 4 | Solve: dependency resolution on osat | done |
| 5 | Repository: metadata, channels, fetch and publish, in a directory, over HTTPS and in S3 | done |
| 6 | Tree: state, trust, transactions | |
| 7 | Engine: the embedding API | |
| 8 | Credentials: where a repository's secrets are kept | |
| 9 | Command line, bootstrap, migration | |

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

## Archives

A package is one `.opkg` file: a 16 byte preamble, the manifest, and the contents of each file,
compressed with Zstandard. `Design.md` has the format.

```rust
use orbital::{archive::Archive, build::{Builder, Defaults}, opkgfile};

// what the package is, from its Opkgfile
let spec = opkgfile::load("Opkgfile".as_ref(), &options)?;
// with everything under dist/, written as formae@1.2.3_20261221T093000Z-darwin-arm64.opkg
let builder = Builder::from_spec(spec, "dist".as_ref(), &Defaults::default(), false)?;
let (manifest, path) = builder.write_into(".".as_ref())?;

// signed, as a second file
let mut archive = Archive::open(std::fs::File::open(&path)?)?;
archive.sign(&key, signed_at, &mut signed)?;

// read: who made it, and that the contents are what the manifest says
let mut archive = Archive::open(std::fs::File::open(&path)?)?;
archive.manifest().verify(&trust, &policy)?;
archive.check_contents()?;
```

- **An archive has one manifest, in one form,** and no byte the manifest does not account for.
  Opening one checks that.
- **Every file is checked** against its size and digest when it is read or extracted.
- **A build takes nothing from who runs it but the environment:** not the user's name and not the
  clock. An Opkgfile reads the environment with `read("env:NAME")`, for a version or build metadata.
- **An Opkgfile is written in [Pkl](https://pkl-lang.org) and evaluated in process.** No `pkl` has
  to be installed, and an Opkgfile cannot fetch anything.

Two features choose what is compiled. Both are on by default.

| Feature | Adds |
|---|---|
| `archive` | `orbital::archive` and `orbital::build` |
| `pkl` | `orbital::opkgfile`, and `archive` |
| `repository` | `orbital::repository`, and `archive` |
| `https` | reading a repository over HTTPS, and `repository` |
| `tree` | `orbital::tree`, and `repository` and `solve` |
| `s3` | a repository in an S3 bucket, and `https`. Not on by default: it brings AWS's client |
| `solve` | `orbital::solve` |

Without either, the crate is the model alone and does no I/O.

Pkl is evaluated by [our fork](https://github.com/platform-engineering-labs/pklr) of
[pklr](https://github.com/jdx/pklr), which has `pkl:semver` and keeps methods apart from
properties and types, as Pkl does.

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
The archives in the vectors are put together byte by byte, with compressed data written out in the
test and not made by a compressor, so they do not change when a compressor does.
The signature vectors hold keys made fresh on each run, so regenerating rewrites that file whether
or not anything changed.

## Development

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo test --no-default-features
```

## License

Apache-2.0. See [LICENSE](LICENSE).
