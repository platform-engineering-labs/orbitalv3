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
The first seven layers are done, here and in Go. There is no command line yet.

| Layer | What it is | |
|---|---|---|
| 1 | Model: names, versions, requirements, platforms, headers, manifests, actions, signatures | done |
| 2 | opki additions: the repository and signature records | done, in opki 0.2.0 |
| 3 | Archive: the `.opkg` format, building from an Opkgfile, signing | done |
| 4 | Solve: dependency resolution on osat | done |
| 5 | Repository: metadata, channels, fetch and publish, in a directory, over HTTPS and in S3 | done |
| 6 | Tree: state, trust, transactions | done |
| 7 | Engine: the embedding API | done |
| 8 | Credentials: where a repository's secrets are kept | put off |
| 9 | Command line and bootstrap | |
| 10 | Cleanup: retiring pel-manager, and migration | |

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

## The engine

What a program embeds is Orbital on one tree. It is begun with which tree, and nothing is on
unless it is asked for: a tree is opened to read.

```rust
use orbital::engine::{Dependents, InstallTarget, Orbital, View};

// read a tree: nothing reaches outside it, and no resolver is made
let mut orbital = Orbital::current().open()?;
for package in orbital.installed()? {
    println!("{}", package.id());
}

// change one: proposed, shown, and then applied
let mut orbital = Orbital::at("/opt/pel").writable().switch_user().open()?;
let report = orbital.refresh()?;
for (repository, why) in report.failures() {
    eprintln!("{repository} was not refreshed: {why}");
}
// a package by name, an archive in a file, and one at a URL, together
let targets: Vec<InstallTarget> = ["platform.engineering/formae", "./extra.opkg"]
    .iter()
    .map(|text| text.parse())
    .collect::<Result<_, _>>()?;
let proposal = orbital.propose_install(&targets)?;
for operation in proposal.operations() {
    println!("{} {}", operation.change.as_str(), operation.package);
}
let applied = orbital.apply(&proposal)?;

orbital.remove(&["formae".parse()?], Dependents::Keep)?;

// a repository of the trust list, by its one name
let repository = orbital.repository(&"platform.engineering/pel".parse()?)?;
for listed in repository.contents(View::All)? {
    println!("{} {}", listed.platform, listed.entry.id());
}
repository.publish(&["./formae.opkg".into()], &["stable".parse()?])?;
```

What `Orbital` is made of, each step on its own, is in `orbital::engine::foundation`.

What reaches outside a tree is three things, and a program may give its own of any one and keep
the standard ones of the rest:

```rust
let remote = Provided {
    trust: MyResolver::new(),  // TrustLookup: a publisher's trust
    backends: Online::new()?,  // Backends: the stores of repositories
    fetcher: Online::new()?,   // Fetcher: a file by its URL
};
let orbital = Orbital::at("/opt/pel").remote(remote).open()?;
```

### Moving from the names before the review of December 2026

Nothing was released under the old names, so they are gone and not deprecated.

| Before | Now |
|---|---|
| `Open::new(Which::At(path), remote)` | `Orbital::at(path).remote(remote)` |
| `Open::new(Which::Current, remote)`, `Which::OfProgram` | `Orbital::current()`, `Orbital::of_program()` |
| a remote was required | `.remote(..)` is optional: without one, what reaches outside is made when first needed |
| `.repositories(list)` when opening | `.managed_repositories(list)` |
| `install(&[Request])`, `install_with(&[Request], &[Brought])`, `bring(text)` | `install(&[InstallTarget])` |
| `remove(&[Request], true)` / `false` | `remove(&[Reference], Dependents::Remove)` / `Dependents::Keep` |
| `update`, `status`, `info`, `contents` with a `Request` | the same with a `Reference` |
| `set_frozen(&[Request], true)` / `false` | `freeze(&[Reference])` / `thaw(&[Reference])` |
| `install`, `remove`, `update`, `apply` gave `Option<TransactionId>` | they give `Applied`: `.transaction`, `.marked` |
| `proposal.operations`, `.fetch`, `.jobs` | `proposal.operations()`, `.fetch()`, `.jobs()`, and `.marks()`, `.is_noop()` |
| `refresh()` gave `Vec<Refreshed>` | it gives `RefreshReport`: `.repositories()`, `.failures()`, `.is_complete()` |
| `tree::Refreshed`, `repository::Refreshed` | `tree::RepositoryRefresh`, `repository::PlatformRefresh` |
| `repository_contents(name, all)`, `publish(name, ..)`, `yank(name, ..)`, `init_repository(name)`, `reset_repository(name)` | `repository(&name)?` and then `.contents(View::Subscribed \| View::All)`, `.publish(..)`, `.yank(..)`, `.init()`, `.reset()` |
| `set_channel(name, id, channel, true)` / `false` | `.add_to_channel(id, channel)` / `.remove_from_channel(id, channel)` |
| a repository named by text, or by a publisher and a name apart | `RepositoryName`, parsed from `publisher/reponame` |
| `engine::{obtain, propose, apply, retry, resolve, fetch, validate, bring, find_sudo, ..}` | `engine::foundation::{..}` |
| `Repository::init()` emptied a store | `init()` deletes nothing; `reset()` empties a repository |
| `Source::get`, `Store::put` | `Source::read_versioned` gives `Got::{Missing, Unchanged, Found}`; `Store::write_if` gives `Wrote::{Written, Conflict}`; `size` gives `Size::{Missing, Known, Unknown}` |
| a key was a `&str`, checked by each store | `ObjectKey`, checked once when made: `ObjectKey::marker()`, `::metadata(platform)`, `::archive(id, platform)`; a listing takes a `Prefix` |
| `impl Remote for ..` | implement `TrustLookup`, `Backends` and `Fetcher`, which together are a `Remote`; `Provided { trust, backends, fetcher }` makes one of three that are apart |
| a repository was changed through its store only | `Backends::operations(entry)` gives its `repository::Operations`, which is the repository in the store unless said otherwise |
| each name read the tree's metadata | `Catalog::of(&tree)` once, and `resolve_in`, `install_jobs_in`, `propose_from` |
| `.remote(Box::new(r))`, `.chooser(Box::new(c))`, `.progress(Box::new(p))`, `.clock(fn)` | `.remote(r)`, `.chooser(c)`, `.progress(p)`, and `.clock(..)` takes any closure |
| `status`, `info`, `contents`, `fetch` and every `propose_*` took `&mut self` | they take `&self`: only what changes the tree takes `&mut self` |
| a repository handle changed every platform | `.on(&[platform])` says which, and `.pruning(count)` how many versions are kept |
| `platform.os`, `platform.arch`, `Platform { .. }` | `platform.os()`, `platform.arch()`, `Platform::new(..)?` or `Platform::LINUX_ARM64` and the other constants |
| `platform.accepts()` gave three, with repeats for `linux-all` and `all-all` | it gives each once |
| `id.name`, `id.version`, `Id { .. }` | `id.name()`, `id.version()`, `id.build_time()`, `Id::new(..)?` |
| `requirement.name`, `.method`, `.operator`, `.version`, `Requirement { .. }` | `requirement.name()`, `.method()`, `.operator()`, `.version()`, `Requirement::new(..)?` or `Requirement::any(..)` |
| `manifest.header().id()?` | `manifest.id()` |
| `installed.header`, `entry.header`, `Installed { .. }`, `.header.id()?` | `installed.header()`, `entry.header()`, `Installed::new(..)?`, `Entry::new(..)?`, and `.id()`, which cannot fail |
| `Job::Remove { dependents: bool }` | `dependents: solve::Dependents`, which `engine::Dependents` is |
| `Builder::from_spec(.., restrict)` | `Builder::from_spec(.., Undeclared::Include \| Undeclared::Leave)` |
| `KeyStore::import(.., replace)` | `KeyStore::import(.., Existing::Keep \| Existing::Replace)` |
| `set_repositories` gave `(RepositoryName, &str)` | it gives `RepositoryChange { repository, done: TrustChange }` |
| `Check::unlisted` and `gc` gave `String` | they give `ObjectKey` |
| `Repository::new(store, publisher, name)`, `Metadata::create(path, &publisher, &name, ..)`, `find(&publisher, &name, ..)`, `metadata_path(&publisher, &name, ..)` | each takes a `RepositoryName`; `Repository` and `Metadata` have `.repository()` |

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

Features choose what is compiled. All are on by default but `s3` and `dns`.

| Feature | Adds |
|---|---|
| `archive` | `orbital::archive` and `orbital::build` |
| `pkl` | `orbital::opkgfile`, and `archive` |
| `repository` | `orbital::repository`, and `archive` |
| `https` | reading a repository over HTTPS, and `repository` |
| `tree` | `orbital::tree`, and `repository` and `solve` |
| `s3` | a repository in an S3 bucket, and `https`. Not on by default: it brings AWS's client |
| `solve` | `orbital::solve` |
| `engine` | `orbital::engine`, and `tree` |
| `dns` | looking a publisher's trust up in DNS, and the standard `Online`, with `engine` and `https`. Not on by default: it brings a resolver |

Without any, the crate is the model alone and does no I/O.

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
