# Plan: Orbital in Rust, then orbital-go

Written on 2026-12-20, revised on 2026-12-21, and brought into line with what is built on
2026-12-24. On that day layers 0 to 7 and 9 are built and released, layer 8 is put off, and
layer 10 is not started: the table under "How the work is layered" has each. Layer 10 was
designed on 2026-12-28.

The goal is to port [orbital](https://github.com/platform-engineering-labs/orbital) from Go to Rust
and to finish it on the way: many ideas in the Go code base are started and not completed. The
library side of the Rust result is then ported to Go as
[orbital-go](https://github.com/platform-engineering-labs/orbital-go), with no CLI. A shared library,
`pelz` in Rust and `pelz-go` in Go, comes first and holds what is repeated across the projects.

The plan is based on a reading of the Go orbital at commit `27f9766` (branch `orbital-v2`), of opki,
osat, their Go ports, pelx and pel-manager, and a shallow grep of the other PEL projects.
[Solver.md](Solver.md) covers dependency resolution and is not repeated here.

## Design changes

These are decided. Each is placed in a layer below.

1. **opki and osat replace the home-grown parts.** opki takes over signing, verification, trust and
   DNS lookups. osat takes over the SAT solver.
2. **The signature action carries two signatures:** one for the header and one for the manifest.
   A header can then be verified on its own, wherever it is stored, so repository metadata is not
   signed.
   - **Why this is enough:** a package's dependencies are listed in its header, so everything the
     solver acts on is signed. Nothing a repository says about a package is trusted beyond what
     the header carries.
   - **What it allows:** a repository can be a server that answers queries, and not
     only a blob store holding a fixed file. A server cannot sign an answer it builds per request.
   - **What a repository still controls:** which packages it lists and in which channels. It can
     list an old version and leave out a new one. That is accepted as the repository's role; it
     cannot make a client install anything the publisher did not sign.
3. **Packages are named with their publisher:** `install whatever.com/packagename`. There is no
   global namespace to fight over. A short name, `install packagename`, is resolved first: the
   publisher is looked up through the trust list, whose entries are shorthand or fully qualified
   repositories, and the resolved name is confirmed with the user.
4. **opki gains two DNS records for orbital to use:**
   - **Trust discovery record:** resolves a shorthand repository, `publisher/reponame`, to a fully
     qualified repository URI that includes the repository type.
   - **Bootstrap record:** describes the signature action for a named thing in DNS. It carries a
     type, for example `type=opkg`.
5. **Tree handling is refined** so that the metadata stored for installed packages works in more
   situations. It was decided with layer 6, on 2026-12-22: see "What is installed" there.
6. **Orbital bootstraps its own trees, and pel-manager is shut down.** This includes a Treefile
   that lists the packages to install, among other things.
   - **A tree's repositories become database records,** managed with CLI commands, and no longer a
     list in `tree.pkl`. These records are the trust list. An entry is a repository, given in
     shorthand or in full, its priority, its channels, a publish URI, a prune count and an enabled
     flag.
   - **Keys are fetched automatically through opki.** Nobody imports certificates by hand.
   - **The default repositories are added when a tree is initialised.** Superseded
     2026-12-24: `ops tree init` makes a tree with no repository, and a tree is given its
     repositories by `ops apply` and a Treefile, which is how `setup.sh` makes one. See layer 9.
     Changed again 2027-01-02: `ops tree init` gives a new tree the default repository and
     installs `ops` in it, and `--empty` makes one with none.
7. **Channels are layered again.** A repository is used with a list of channels, not a single one.
   A tree following `dev` and `stable` sees the packages of both, so the dependencies of a
   development build do not have to be published to the `dev` channel as well.
8. **KSUIDs are the millisecond variant,** in Rust and in Go, wherever a KSUID is used. The Go
   orbital uses the standard one, which has one-second resolution, for transaction ids.

## How the work is layered

The work goes bottom-up in layers. A layer is finished before the next one starts, and only the
current layer is planned in detail. Each layer goes through the same steps, which are the steps opki
and osat already followed:

1. Write the rules for the layer: formats and behaviour, as crate documentation or a section of a
   design document.
2. Implement it in Rust with tests.
3. Freeze its test vectors under `testdata/vectors/`.
4. Port it to Go against the same vectors, with an interop job that fails when the two differ.
5. Release both.

Step 5 was relaxed by the owner, by 2026-12-23, so that the thing could be tested: orbital and
orbital-go were to be released only when every layer is done, and are released as 0.x, whose
API may change in a minor release. Every release is cut by a workflow that is started by hand.

| Layer | What it is | Rust | Go | Status on 2026-12-24 |
|---|---|---|---|---|
| 0 | Shared library | `pelz` | `pelz-go` | Built. pelz v0.2.0, pelz-go v0.1.0 |
| 1 | Model: names, versions, requirements, platforms, headers, manifests, actions | `orbital` | `orbital-go` | Built in Rust and Go |
| 2 | opki additions: the discovery and bootstrap records | `opki` | `opki-go` | Built. opki v0.5.0, and opki-go level with its library since 2026-12-30 |
| 3 | Archive: the `.opkg` format, build, read, validate, sign | `orbital` | `orbital-go` | Built in Rust and Go |
| 4 | Solve: pool and the osat encoding | `orbital` | `orbital-go` | Built in Rust and Go |
| 5 | Repository: metadata, layered channels, discovery, fetch and publish | `orbital` | `orbital-go` | Built in Rust and Go, without `ops://` |
| 6 | Tree: state, trust, cache, lock, transactions | `orbital` | `orbital-go` | Built in Rust and Go |
| 7 | Engine: the embedding API, name resolution, Treefile | `orbital` | `orbital-go` | Built in Rust and Go |
| 8 | Credentials: **put off** (2026-12-23), see the TODO at the end of this plan | `orbital` | `orbital-go` | Put off |
| 9 | CLI and bootstrap | `ops` binary | none | Built and released |
| 10 | Cleanup: retiring pel-manager, and migration from v2 | `ops` binary | none | Upgrading a tree is built and released (v0.9.0). The rest is not started |

Layers 1 and 4 do no I/O. Layer 2 comes after layer 1 because the bootstrap record describes the
signature action, which layer 1 defines.

**Releases.** orbital: v0.1.0 and v0.2.0 on 2026-12-23, and v0.3.0, v0.4.0, v0.5.0, v0.5.1,
v0.5.2 and v0.6.0 on 2026-12-24, and v0.6.1 on 2026-12-26. orbital-go: v0.4.0 on 2026-12-24, its first, numbered to match
orbital; no v0.5.x, since no library code changed in those; v0.6.0, with orbital's; and v0.7.0
the same day, which changed only how the Go module is built and has no orbital beside it, so
the two are numbered apart from there; and v0.7.1 on 2026-12-26, with orbital v0.6.1. opki: v0.3.0 on 2026-12-23, and
v0.4.0 and v0.4.1 on 2026-12-24. pelz: v0.1.0 on 2026-12-21 and v0.2.0 on 2026-12-24. What each
release of orbital changed is in [Changelog.md](../Changelog.md).

## Decisions on approach

These are decided.

- **A clean break in formats.** v3 does not read v2 archives, repositories or trees. Packages are
  rebuilt and republished. A tree is the exception, and only to be upgraded: `ops tree upgrade`
  reads a v2 tree once, to make it a v3 one. See layer 10.
  - Superseded 2026-12-28: the last v2 release of `ops` was to get an export command that
    writes a tree's state as JSON, which v3 imports, so that no Rust code has to read bbolt.
    That needs a new v2 release on every machine before it can be upgraded. `ops` reads the
    bbolt file itself instead, to read and never to write.
- **SQLite replaces storm and bbolt everywhere:** tree state, the tree registry, the trust store and
  repository metadata. One schema file is shared by Rust and Go, and vectors include databases
  written by one side and read by the other.
  - **In Rust: `rusqlite`, with SQLite built in** (decided 2026-12-22, for now).
    [Turso](https://github.com/tursodatabase/turso), the rewrite of SQLite in Rust, was the
    first choice and was checked: its files are SQLite's, but a Turso process and a SQLite one
    on a database at once destroy it, and Go uses SQLite. What was found is under layer 5.
  - **In Go:** `modernc.org/sqlite`, which needs no cgo.
- **Pkl is evaluated in-process, with no `pkl` binary shipped.**
  - **In Rust:** `pklr`, which opki uses, from crates.io at 8.0.0 or later, which has
    `pkl:semver`, which orbital's Pkl files need. Until 2026-12-24 it was a fork of ours
    (decided 2026-12-21): what the fork was for, and the return to upstream, are under layer 3.
  - **In Go:** orbital-go reads `tree.pkl`. It uses `pkl-go` built against the new libpkl, in
    place of running the `pkl` binary as `pkl-go` does today.
- **The Go port follows each layer,** not the whole Rust rewrite. This finds format rules that are
  hard to implement in Go while they are still cheap to change.
- **One crate with features,** as opki does: library `orbital`, binary `ops` behind a `cli` feature,
  and features for S3, HTTPS and DNS so that an embedder compiles only what it uses. In Go, features
  become subpackages. Superseded 2026-12-23 for the binary: `ops` is a crate of its own, `ops`,
  in the same workspace, so that an embedder does not carry what a terminal needs. The library
  is one crate with features, as said.
- **Names.** The crate is `orbital` and the binary is `ops`. This repository is renamed from
  `orbitalv3` to `orbital` when everything is done.

## Layer 0: pelz and pelz-go

### What the survey found

- **Little shipped library code is repeated between opki and osat.** The only thing both ship is the
  convention of an error with a stable string code.
- **The repetition is elsewhere:**
  - Test-vector harnesses: three copies in Rust and three in Go.
  - CLI scaffolding: clap styles, tracing setup and Pkl loading are copied from one Rust
    binary to the next. Five Go binaries share the same five lines of fang setup.
  - AWS configuration loading: at least six copies with three different behaviours. `us-west-2` is
    hard-coded as the default region in four places.
  - Go path helpers: `pelx/filepath` and `orbital/x/filepath` are the same file, and formae has a
    third version.
  - CI and release workflows: four repositories, about nine tenths identical.
- **[pelx](https://github.com/platform-engineering-labs/pelx) already exists.** Five Go binaries
  import its `theme` package and one imports `filepath`.

### Rules for what goes in

- **osat and osat-go do not depend on pelz at run time.** Both advertise having no dependencies.
  They may use the vector harness as a test-only dependency.
- **opki's types stay in opki:** `Domain`, `KeyId`, `Digest`, `Algorithm`, `Envelope` and the PEM
  handling. They are opki's published formats and have vectors. Orbital imports them from opki.
- **No shared error type.** Each crate keeps its own error enum and its own codes.
- **pelz with no features pulls no heavy dependency.** Anything that needs clap, tokio, the AWS SDK
  or serde sits behind a feature. In pelz-go the same split is by subpackage, and the root package
  uses only the standard library.
- **Something moves into pelz when a second user appears,** not in anticipation. Each later layer
  starts by listing what it needs from pelz.

### Contents

The first release holds what has two or more copies today. The rest is added when the layer that
needs it starts.

| Area | Contents | Comes from | When |
|---|---|---|---|
| Error codes | A `Code` trait in Rust; an interface and `CodeOf(err)` in Go | opki, osat and both ports | First release |
| Vector harness (feature `testing`) | Load `testdata/vectors/<topic>.json`; check that the file is current; regenerate it; unique case names; `"ok"` or code outcome; minimum-count guard in Go | `opki/tests/*.rs`, `osat/tests/solve.rs`, both ports | First release |
| Hex and ids | Strict lower-case hex; the fixed-size value with a canonical text form and serde as a string | `opki/src/digest.rs`, `key_id.rs`, `opki-go/keyid.go` | First release |
| Files and paths | Create-new with mode 0600; atomic replace with a unique temporary name and fsync; home expansion that leaves `~user` alone; I/O errors that name the path | `opki/src/cli/pki.rs`, pelx, `orbital/x/filepath`, formae | First release |
| CLI (feature `cli`) | clap styles; tracing to stderr; text or `--json` output; confirm prompt; `-` for stdin; Pkl file to a typed value; duration parser; a sandbox for testing a binary | `opki/src/main.rs`, `opki/src/cli/`, `opki/tests/cli.rs` | First release |
| Theme | The pelx palette for clap, in Rust only | pelx | First release |
| AWS (feature `aws`) | Default credential chain; default region; anonymous fallback; bucket region lookup | opki, opki-go, `orbital/x/aws` | First release for config and region; the S3 parts with layer 5 |
| Workflows and conventions | The same CI, release and interop workflows as osat and osat-go; `Conventions.md` | osat, osat-go | First release |
| Timestamps and JSON files | Strict whole-second UTC timestamps; pretty JSON with a trailing newline | `opki/src/envelope.rs`, `trust.rs` | Layer 1, if orbital uses the same forms |
| File copy and lock files | Streaming copy; a lock file that is not deleted on unlock | Five copies and three copies inside the Go orbital | Layer 5 |
| Privilege | Is the user root; is a sudo session active; re-run under sudo | `orbital/sys/sys.go` | Layer 6 |

Left out on purpose:

- **Most of pelx.** Its `theme` package styles Go command lines, and there is no Go CLI in this
  work: orbital-go is a library, and the Go `ops` and pel-manager go away. Only the path helpers
  move to pelz-go. pelx stays as it is for the programs that still import it, and is archived when
  the migration to v3 is complete.

- **Collection helpers** (`Map`, `Unique`, `FilterMap`). The standard libraries cover them.
- **Platform names** (`linux`, `darwin`, `x8664`, `arm64`, `all`). They are part of orbital's file
  names and repository layout, so they belong to layer 1. Other programs get them from orbital-go.
- **A SQLite helper.** Only orbital would use it.

### Status

Built and released on 2026-12-21.

- **pelz:** the first-release contents above, with features `serde`, `testing`, `cli` and `aws`.
  Tests, clippy on every feature set and `cargo fmt` pass. With no features it has no dependencies.
- **pelz-go:** error codes, hex, durations, `fsx`, `vectortest` and `awsx`. Tests with the race
  detector, `go vet`, `gofmt` and `go mod tidy -diff` pass. It has no counterpart for `cli`.
- **Shared vectors:** hex, home expansion and durations, identical in both repositories.
- **The harness was tried on a copy of osat:** its tests pass on `pelz::vectors`, and regenerating
  `solve.json` through it gives the same bytes.

Both are public on GitHub and released as v0.1.0, with CI, the release workflows and the interop
workflow passing. pelz v0.2.0 followed on 2026-12-24, on `pklr` 8.0.0; pelz-go is v0.1.0.

### Adoption

Done on 2026-12-21 and pushed, with CI passing in all four repositories.

- **opki:** the command line takes its help colours, logging, output, prompts, file writes, duration
  parsing and Pkl loading from pelz, behind the `cli` feature. The vector tests and the CLI tests'
  sandbox use pelz as a dev-dependency. The library itself is untouched.
- **osat:** the vector test uses the harness, as a dev-dependency.
- **opki-go:** `(*Error).ErrorCode()` added; the vector tests use `vectortest`. This puts pelz-go in
  its `go.mod`, and raises the AWS SDK versions there to the ones pelz-go needs.
- **osat-go:** `(*Error).ErrorCode()` added, and the error codes renamed to the convention: `Code`
  and `CodeXxx`. That changes its API, so its next release is v0.2.0. It does not use `vectortest`:
  Go has no test-only dependencies, so that would put pelz-go in a `go.mod` that is meant to stay
  empty.

Left as it is:

- **opki's library** does not use pelz: its hex checks, its serde-as-text code and its Route 53
  configuration loading stay its own, so that it gains no dependency.

### Done when

All four hold:

- opki's and osat's test suites pass on the shared harness, and their vector files are unchanged.
- `cargo tree` for osat shows no pelz outside dev-dependencies, and `osat-go/go.mod` still requires
  nothing.
- opki built with `--no-default-features` has the same dependencies as before.
- opki-go's and osat-go's tests pass, and their vector files are unchanged.

One test fails on this machine and did before the change: opki's OpenSSL cross-check, because the
system `openssl` is LibreSSL 3.3 and cannot load an Ed25519 key.

## Later layers in outline

These began as scopes, not designs, and each was planned in detail when it started: layers 1 to
7 and 9 now also record what was decided and built. "Finishes" lists ideas the Go code starts
and does not complete.

### Layer 1: model

Built on 2026-12-21 in Rust and in Go. The rules are in [Design.md](../Design.md).

- **Rust:** the `orbital` crate. Tests, clippy and `cargo fmt` pass.
- **Go:** `../orbital-go`. Tests with the race detector, `go vet`, `gofmt` and `go mod tidy -diff`
  pass.
- **Shared vectors:** ten files with 550 cases, identical in both repositories. The expected result
  of every case was written by hand, and the Go implementation passed all of them on its first run.

What was decided while writing the rules, beyond the design changes above:

- **Names.** A name is 1 to 64 characters from `a-z`, `0-9`, `-`, `_`, `.` and `+`, starting with a
  letter or a digit and not ending with `-`, `_` or `.`. It may end with `+`, as in `g++`. The publisher is an opki domain, so it is lower-cased and written as IDNA
  A-labels.
- **The header keeps `name` and `publisher` as two fields.** A requirement's `name` is the full
  `publisher/name`.
- **No build metadata.** A version has no `+build.42` part. The build time says which build it is,
  and with metadata two versions could be the same build and still have different ids.
- **Versions.** The build time is optional in the text form and is written only when there is one.
  The Go orbital always wrote one, with year 1 standing for none. Versions have one total order.
  A requirement version without a build time stands for every build of that release, which is what
  makes `EQ`, `GTE` and `LTE` come out right for equal versions.
- **Platforms.** Six of the nine pairs are valid: `linux-x8664`, `linux-arm64`, `linux-all`,
  `darwin-arm64`, `darwin-all` and `all-all` (decided 2026-12-22).
  - `darwin-x8664` is not: there are no packages for Macs with Intel processors, which Pkl has
    stopped building for as well.
  - `all-x8664` and `all-arm64` are not: a binary for a processor is for an operating system too.
    The Go orbital produced `all-arm64` and never fetched or published it.
  - The builds are for `darwin-arm64`, `linux-arm64` and `linux-x8664`.
- **File digests are opki digests:** `sha512:` and 128 hex characters, where the Go orbital used
  bare SHA-256 hex. An empty file has the digest of no bytes, not an empty string.
- **Modes are four octal digits.** The first holds the set-user-id, set-group-id and sticky bits.
- **Paths are checked in the model.** A path is relative and has no `.` or `..` component, and
  nothing can be listed beneath a file or a symlink of the same package.
- **The signature action holds two opki envelopes,** made with the same key at the same time. It
  states what they share once (`v`, `alg`, `key_id`, `signed_at`) and has the `digest` and `sig`
  of each under `header` and `manifest`. A manifest may have several signature actions, one per
  key; any one that verifies is enough.
- **The digests stay in the signature,** though a verifier works them out again: the bootstrap
  record can then say what was signed before anything is fetched. The DNS form of that record is
  layer 2's to choose and need not be this JSON.
- **The written form of JSON is fixed** in Design.md, and both implementations read and write it
  with a small reader and writer of their own. Go's `encoding/json` matches field names without
  regard to case, keeps the last of a repeated field and repairs invalid UTF-8, so it could not
  be made to agree with a strict reader.
- **Reading is strict.** An unknown field, a field given twice, a `null`, or a number written any
  way but as plain digits is rejected.
- **`provides` is for a publisher's own names.** A package provides only names of its own
  publisher, so that a package from one publisher cannot stand in for another publisher's. It takes
  `ANY`, for the name alone, or `EQ` with a version that has no build time, for one release of
  it. It is meant for virtual names, renames and replacements within a publisher.
- **No version ranges.** The operators stay `ANY`, `EQ`, `EXQ`, `GTE` and `LTE`; there is no `LT`
  or `GT`. A range such as "at least 1.0 and below 2.0" lets a package be satisfied by versions
  its author never saw, which is a weakness as much as a convenience.
  - **TODO: revisit ranges.** If real packages turn out to need an upper bound that excludes a
    version, look at `LT` and `GT` again. The point to settle then is pre-releases: by semantic
    versioning `2.0.0-rc.1` is below `2.0.0`, so `LT 2.0.0` would admit it.
- **Headers and manifests have a format version,** `v`, which is 1. It is looked at before
  anything else, so that a client can tell a newer format from a broken file.
- **No control characters** in anything a package says about itself: paths, symlink targets,
  owners, the originator, license and summary, and metadata. A description may have newlines and
  tabs. This keeps a package from writing to the terminal of whoever lists it.
- **Limits:** at most 256 requirements; at most 64 metadata namespaces of at most 64 keys each;
  namespaces and keys of 1 to 255 characters and values of at most 1024.
- **Left for later layers:** the package file name, which depends on the repository layout
  (layer 5), and what `provides` means to the solver (layer 4).

Both are pushed. They were not to be released until every layer is done. That was relaxed, so
that the thing could be tested: orbital is released since v0.1.0 on 2026-12-23, and orbital-go
since v0.4.0 on 2026-12-24.

### Layer 2: opki additions

Work in opki and opki-go, not in orbital (change 4).

- **How a repository comes to be trusted** (decided 2026-12-21). A repository is added to a tree's
  trust list in one of two ways:
  - **With discovery:** by its shorthand, `whatever.com/reponame`, which the discovery record
    resolves to a type and a URI.
  - **Without discovery:** by its full URI, such as
    `https://packages.whatever.com/ops/whatever.com/reponame`.

  Once a repository is trusted and its metadata refreshed, the packages it lists are known
  locally by their full names, such as `whatever.com/somepackage`. So a publisher has no default
  repository: installing a package never triggers discovery, and a package name is looked up
  only in the metadata the tree already has.
- **Trust discovery record** (designed 2026-12-21). Resolves `publisher/reponame` to a repository
  URI. The Go orbital's `docs/PKI.md` lists an `_ops_disc` record that no code queries; this
  finishes it, in opki.
  - **Where:** `_repo._opki.<authority>`, one TXT record per repository.
  - **What:** `v=opki1; k=repo; n=<name>; u=<uri>`.
  - **`n`** is 1 to 63 characters of `a-z`, `0-9` and `-`. Two records with the same `n` fail
    the lookup.
  - **`u`** is a URI with a scheme, without whitespace or `;`. opki looks no further into it.
  - **No type tag.** The URI's scheme says what kind of repository it is.
  - **opki does not know the shape of a repository URI.** That a path ends in
    `/<publisher>/<reponame>`, and that those match the publisher looked up and the `n` of the
    record, is orbital's rule and is checked in layer 5.
  - **Used only** when a repository is added to the trust list by its shorthand.
- **Signature record** (designed 2026-12-21; this is the bootstrap record). Publishes signatures
  for the builds of a named file, so that a build can be found and checked from DNS alone.
  - **For bare files only.** A package needs no record: an `.opkg` carries its own signatures
    and is verified against the publisher's certificates like any other. The record is for things
    that carry none, above all the `ops` binary that `setup.sh` fetches.
  - **Where:** `<name>._sig._opki.<authority>`, one TXT record per build. The name is a DNS
    label: 1 to 63 characters of `a-z`, `0-9` and `-`.
  - **What:** `v=opki1; k=sig; u=<uri>; alg=…; id=<key id>; at=…; d=<digest>; s=<signature>`,
    and any other tags.
  - **To opki it is a location, an envelope over the file's bytes, and tags it does not know,**
    which it hands back as they are written. There is no type tag: a different kind of record
    later would be a new `k`, which older readers ignore.
  - **`ver`, `os` and `arch` are orbital's convention,** between `ops` and `setup.sh`: the
    version, operating system and architecture of the build. The signature does not cover them.
    They are trusted because the record is in the publisher's DNSSEC-signed zone.
  - **The latest build** for a platform is the record with the highest version. Only plain
    `major.minor.patch` versions are published in this set, so that a script can compare them as
    three numbers.
  - **The publisher keeps the last few releases and prunes the rest.** A record set has a
    ceiling: about 70 records of this size fit, which is some 23 releases on the three
    platforms that are built. The release of `ops` keeps the newest five.
  - **A build with no record is no longer published.** It is not invalid. An old `ops` that
    finds no record for itself says there is a newer one; it does not fail.
  - **Digests are in hex,** in opki's `sha512:…` form, so that `setup.sh` compares against
    `shasum` output directly.
- **Both records follow delegation.** They are read under the authority, like certificates, so a
  hosted publisher's records live in the operator's zone.
- **Neither joins the trust snapshot.** A lookup returns the records with their expiry, and the
  caller caches them.
- **Built on 2026-12-21** in opki and opki-go:
  - **Library:** both kinds of record are written, read, looked up and published, in Rust and in
    Go. `plan` publishes and prunes them with the certificates.
  - **Command line** (opki only): `repos` in `opki.pkl`; `sign --name --uri --tag`; `verify
    --name`; `dns repos` and `dns sigs`.
  - **Vectors:** `records.json` has 56 new cases for the two kinds, identical in both
    repositories; opki-go passes all 100.
  - **Rules:** in opki's `Design.md`, under "DNS records".
  - **Not run:** the lookups against real DNS. They go through the same resolver as the
    certificate lookups, which has a live test; nothing is published under these names yet.
    Since 2026-12-23 the signature records of `ops` are published, at
    `ops._sig._opki.platform.engineering`, and are read from DNS by `setup.sh` and by
    `ops bootstrap list`.
  - **Since then:** opki v0.3.0 (2026-12-23), and v0.4.0 and v0.4.1 (2026-12-24), which are on
    `pklr` 8.0.0. opki-go was given the newer functions that plan records on 2026-12-30:
    `PlanSigned`, `PlanWithdrawn`, `PlanRepos` and `OnlyCertificates`. Those were all of
    opki's library that had changed since opki-go v0.2.0: the rest of opki v0.3.0 to v0.5.0
    is its command and its `opki.pkl`, which have no Go counterpart.
- **Left to orbital:**
  - **Layer 5:** that a repository URI ends in `/<publisher>/<reponame>`, matching the publisher
    looked up and the record's `n`.
  - **Layer 9:** the `ver`, `os` and `arch` tags, picking the latest build, and `setup.sh`.

### Layer 3: archive

- **Scope:** a new `.opkg` format version, the builder, reader, validator and extraction.
- **Design changes:** signing and verification go through opki (change 1), using the signature
  action from layer 1.
- **Finishes:**
  - **Format version and compression** are written in the header and never checked on read.
  - **Explicit actions in an Opkgfile.** The schema allows them, but they do not appear to decode,
    and no Opkgfile uses them. Unverified by running.
  - **Owner and group options** on the builder exist and are never set.
  - **Extraction** has no path checks and `opkg extract` verifies nothing.
- **The check that `pklr` evaluates orbital's Pkl files** (run 2026-12-21, pklr 7.0.1, against
  pkl 0.31.0). Opkgfiles stay in Pkl.
  - **What works:** the schema served from memory under the `orbital:` scheme, `amends` and
    imports within it, an import of a file beside the Opkgfile, `read("env:…")`, `read("prop:…")`
    and `read?`, with the environment and the properties supplied by the caller. No `pkl` binary
    is involved.
  - **What does not:** `pkl:semver`. All 23 Opkgfiles found use `semver.Version(…)`, and semver
    stays in Pkl (decided 2026-12-21): versions are not to become plain strings.
  - **It is missing in the newest pklr too.** 7.0.1 is the latest release, and the `main`
    branch as of 2026-12-21 (commit `725d95c`) has no `pkl:semver` either.
  - **Why adding it is not a small change.** Pkl's own semver module has a function and a class
    both called `Version`. Pkl keeps methods and classes apart; pklr looks both up in one place,
    so the function hides the class. Tried on a scratch copy of pklr with the module embedded:
    - With the function renamed, the whole module gives the same results as `pkl`: parsing,
      `toString`, `isLessThan`, the comparator.
    - With the real names, a type check fails, the values it builds are plain objects without
      the class's methods, and an output converter keyed on `semver.Version` never returns.
    - Letting the type check through fixes the first of those and not the other two.

    So pklr needs methods and classes looked up separately before `pkl:semver` can be added.
  - **Otherwise the two agree.** With versions rewritten as strings, only to test everything
    else, 26 files evaluate to the same JSON under pklr and under `pkl`.
  - **One other difference:** a constraint on a property of the module itself is not enforced by
    pklr when a file amends it. `name: String(matches(Regex(…)))` let `"Demo"` through, where
    `pkl` rejects it. The same constraint on a property of a class is enforced.
- **Pkl's `Uri` type** (checked 2026-12-21, pklr 7.0.1 against pkl 0.31.0). `tree.pkl` types its
  repository addresses as `Uri`.
  - **It evaluates the same under both:** as a property, a nullable property, a default taken
    from another property, in a `Listing`, in a `Mapping`, and inside a class. Every value comes
    out as the string that was written.
  - **`Uri` checks nothing.** In Pkl it is another name for `String`: `"not a uri at all"` and
    `""` are accepted by both. The Go orbital got a parsed URL only because `pkl-go` decoded
    the string into one. Orbital has to parse and check addresses itself.
  - **One difference:** pklr accepts a number in a `Listing<Uri>` that is a property of the
    module, where `pkl` rejects it. It rejects one in a `Listing<String>`, in a `Mapping<String,
    Uri>`, and in a `Listing<Uri>` inside a class.
- **Reported upstream** on 2026-12-21 as [jdx/pklr#575](https://github.com/jdx/pklr/issues/575).
- **Decided 2026-12-21: fix pklr in a fork.** On 2026-12-22 the fork became one we keep:
  upstream does not move on what we need, and what upstream changes is taken into the fork
  when we want it.
  - **The fork** is [platform-engineering-labs/pklr](https://github.com/platform-engineering-labs/pklr).
    Orbital pinned a commit of its `main` until 2026-12-24. It is no longer used: see "Back on
    upstream" below. It was archived that day, and not deleted.
  - **What it changes.** Methods have a namespace of their own, as in Pkl, so a method may have
    the name of a property, a class or a type alias. `pkl:semver` is added, which needed that.
    A call names a method and nothing else. Five bugs are fixed, of which two matter here: a
    module that amends another is refused for leaving a required property unset, and
    `pkl:semver` orders prereleases rightly. The fork's `TODO.md` has the rest.
  - **The measure is `pkl`,** not upstream pklr: the Go side evaluates with `pkl-go`. The fork
    passes 657 of 659 of Apple's language snippets that compare as JSON, the same as upstream.
  - **Checked** against `pkl` 0.31.0 on 29 of orbital's Pkl files with their real
    `semver.Version(…)` values: 26 give the same JSON, and the other three are refused by both.
  - **Other differences** between the fork and `pkl` are listed in the fork's `TODO.md`. None
    is known to touch an Opkgfile.
  - **Upstream looked at again** (2026-12-22, `main` at `3420fea`, after 7.1.0). It has
    `pkl:semver` now, and a function and a class of one name. It does not have the rest: a
    module that amends another is not refused for leaving a required property unset, a module
    that mirrors itself from two properties never returns, a `new` typed by an imported alias
    is a `Dynamic`, and a call still names more than a method. The Opkgfile case `no-name`
    fails on it. **We stay on the fork** (superseded 2026-12-24: see the next point). If that
    changes, the Go side's libpkl is to be the version of Pkl that upstream pklr is measured
    against.
  - **Back on upstream** (2026-12-24). pklr 8.0.0 has what the fork was for: methods apart
    from properties, and an undefined inherited property refused. Orbital takes `pklr` 8.0.0
    from crates.io, and every test passes on it, the Opkgfile case `no-name` among them. It is
    measured against Pkl 0.33.1, which is the libpkl the Go side builds. The fork is no longer
    used, and was archived the same day, not deleted: the releases v0.1.0 to v0.4.0 pin a
    commit of it. Upstream is taken from v0.5.0. pelz v0.2.0 and opki v0.4.0 are on `pklr`
    8.0.0 too, and orbital takes those from v0.5.2.
  - **Not chosen:** libpkl from Rust, whose packaging has not been looked at, and shipping the
    `pkl` binary, which the plan set out to avoid.
- **Built in Rust** (2026-12-21), and in Go without Opkgfiles (2026-12-22): the format, reading, checking,
  extracting, building, Opkgfiles and signing. The rules are in `Design.md` under Archives and
  Building.
  - **The format** is new: a 16 byte preamble that starts `OPKG`, the manifest compressed, and
    each file's contents compressed on its own, in path order with no gaps. The format before it
    started `opkg79`, and is refused as not an archive.
  - **Decided while building,** and confirmed on 2026-12-22, with the format above:
    - A requirement's name in an Opkgfile may leave out the publisher, and then means the
      Opkgfile's own. The 23 existing Opkgfiles write `name = "pkl"`.
    - A build's default owner and group are `root` and `root`, never the user who builds. The Go
      orbital used the building user's name unless told otherwise.
    - A mode is taken from the directory without the set-user-id, set-group-id and sticky bits.
    - An Opkgfile may import only the schema, Pkl's own modules and files.
    - An Opkgfile reads the environment the build runs in, since that is where a build finds its
      version and metadata. `Options::new` takes the process's environment; a
      caller may state another, which the test vectors do.
    - Archives are written at Zstandard level 19 unless another is asked for.
  - **Files are compressed several at once** (2026-12-22), each on its own and by one thread, so
    the archive is the same bytes however many: checked for 1 to 1000 at once in both
    implementations. Measured on 48 files of 1.9 MB at level 19: in Rust 10.4 s and 86 MB one
    at a time, 3.9 s and 335 MB four at once; in Go 12.0 s and 272 MB, and 4.3 s and 791 MB.
    So Rust does up to four at once unless told, and Go two.
  - **In Go, nothing of the Zstandard library runs on its own.** Every compressor and
    decompressor works on the goroutine that calls it and is closed by whoever made it, and a
    test counts goroutines and scratch files before and after. The Go orbital before this one
    had to turn the library's own concurrency off in its reader and close a reader it had left
    open.
  - **A reader makes one decompressor** for the files of an archive, not one for each.
  - **Decided 2026-12-22: a reader's window is 8 MiB,** 2^23 bytes, where it was 128 MiB. That
    is what both writers use at the level archives are written with, so it costs nothing there,
    and it bounds what an archive can make an installer hold for each file it reads. Held to
    that window, the levels above 19 gain nothing: measured on 48 files of 1.9 MB, levels 20
    and 22 give an archive of the same size as level 19, with 165 MB and 645 MB of memory
    against 85 MB. So the builders write at levels 1 to 19, and take a higher one for 19.
  - **Decided 2026-12-22: an archive's bytes are not held to be the same across compressors.**
    One writer gives the same archive every time. The Rust and the Go writer give different
    ones for the same package, as would a later version of either compressor, and each is
    signed on its own. Packages are compared by what their manifests say of the contents,
    not by their bytes. Not done: a digest of the manifest without `offset` and `csize`, which
    would make that comparison one value, and recording the compressor in the manifest.
  - **Decided 2026-12-22: the layout is fixed, and the manifest is where change goes.** The
    format is for reading any one file without the others, which the offsets in the manifest
    give. It stays readable from front to back as well, so nothing is ever added after the
    payload. Whatever changes later changes in the manifest's encoding, under a new format
    version. A reader that takes an archive as a stream is not built: it waits for layer 5,
    where fetching shows what it should look like.
  - **The Go port** (2026-12-22) is the package `archive` of orbital-go. It passes the 61 format
    vectors, and archives built by either implementation are read by the other, with the same
    manifest and the same files. It compresses with `klauspost/compress`, which is Go alone, so
    the two write different bytes for the same contents: the format does not say how well to
    compress. Its decoder is limited to a window of 2^27 bytes, as the Rust one is.
  - **Opkgfiles in Go** (2026-12-22) are the package `opkgfile`, on `pkl-go`, with the schema of
    this repository and the same limits: what may be imported and what may be read. It passes
    the Opkgfile vectors. How Pkl is linked is below, under "How orbital-go evaluates Pkl".
    Since the same day it reaches `pkl-go` through the package `schema`: see "Pkl in one place".
- **Whichever evaluates the files, for the Opkgfile schema:**
  - **Every rule is checked in Rust.** The Pkl schema gives defaults and early errors, and is
    not what validity rests on.
  - **Actions need to say what they are.** Evaluated to JSON, a `Dir` and a `File` have the same
    fields and cannot be told apart. A fixed `type` property on each class comes through under
    both evaluators.
- **Finishes:**
  - **Format version and compression** are written in the header and never checked on read.
  - **Explicit actions in an Opkgfile.** The schema allows them, but they do not appear to decode,
    and no Opkgfile uses them. Unverified by running.
  - **Owner and group options** on the builder exist and are never set.
  - **Extraction** has no path checks and `opkg extract` verifies nothing.
- **Vectors:** golden archives that both sides read, and archives that must be rejected.

### Layer 4: solve

- **Scope:** the pool and the osat encoding (change 1), as [Solver.md](Solver.md) set out and
  `Design.md` now says, under Solving. Variables are per `publisher/name@version`.
- **Built in Rust and in Go** (2026-12-22): the pool, the jobs `install`, `remove`, `update`
  and `upgrade`, the two policies, what a solution is, and the reasons when there is none. 67
  cases in `solve.json`, each with a result worked out by hand, among them every behaviour
  Solver.md lists as wrong in the Go code. The two were also run on 60,000 made-up requests,
  a quarter of them with a solution and a third without, and gave the same for every one.
- **Decided 2026-12-22,** where Solver.md left it open:
  - Removing a frozen package is refused before the search: `frozen`.
  - Installing another version of a frozen package has no solution, and the reasons say why.
  - Installing a package that conflicts with an installed one has no solution. Removing the
    other in the same request is how to have it: nothing is removed that was not asked.
  - Removing a package that another needs has no solution, and the reasons name what needs it.
    A `remove` may say to take what needs it too.
  - Orbital records which packages were asked for, as opposed to brought in. It ranks them
    first, and it is what removing what nothing needs any more will go by. That is not built.
  - The search has a limit, 100,000 decisions unless another is given, and says `too-hard` when
    it is reached.
  - `replaces` is left out of this layer and of format version 1. See the TODO below.
- **Repositories are an order of preference, and not a filter** (decided 2026-12-22). The Go
  orbital let a repository's priority beat the version for a package that was asked for and not
  for one that was needed. Now, for both: a package of the first repository is chosen before a
  newer one of the second, and the second's is chosen when the first's cannot be installed. The
  pool is given each package with the place of its repository, which layer 5 knows.
  - One candidate for an id: the first repository's, then the one for the more particular
    platform, then the one given first.
  - An installed package that no repository has is of none, and gives way under `updated` to a
    repository's package of its name, even an older one, unless it is frozen. Superseded
    2026-12-24 (v0.6.0): see the next point.
  - **Nothing moves a package back but its version being named** (decided 2026-12-24, v0.6.0).
    What is older than the installed package of a name is worse than all that is not, the
    installed one among it, under either policy. So an update keeps a package where all there
    is of it is older: where no repository has the installed build, and where a repository
    that comes first has only older ones. Among what is not older, the order of the
    repositories holds as before. An install that names an older version installs it.
  - **An update does not pass the first repository that has the name** (decided 2026-12-26,
    v0.6.1). Where that repository has nothing newer than the installed package, the package
    stays, whatever a later repository has: otherwise a later repository would get past the
    one put first, which is what the order is there to prevent. v0.6.0 took the later
    repository's newer one. The order is still a preference and not a filter: the later
    one's is chosen where something needs it. The cases are in `solve.json`, which has 82.
- **A requirement is met by a package of its own name before one that provides it,** and of
  those that provide it, by the first by name (decided 2026-12-22). The first draft of the rule
  had this the wrong way round: the name that is ranked last is the one chosen.
- **Provides.** Layer 1 says what a `provides` requirement may be. This layer says what it does:
  - A package that provides a name with `ANY` meets a requirement on that name only if the
    requirement asks for no version.
  - A package that provides a release with `EQ` meets any requirement that release would meet.
  - A package may provide a name and conflict with it, which is how a rename keeps the old and
    the new from being installed together. Its own provide is not what it conflicts with.
- **Renames, for now:** the publisher releases a last, empty package under the old name that
  depends on the new one. An update then brings the new package in. This needs nothing new, and
  is a case in the vectors.
- **osat finds a core another way** (osat v0.2.0 and osat-go v0.3.0, 2026-12-22), because of
  this layer. It left out one clause at a time, with a search for each clause, which is every
  dependency and every pair of versions of a name. Measured on made-up pools:

  | Pool | A solution | No solution, before | No solution, now |
  |---|---|---|---|
  | 2,000 packages | 17 to 30 ms | 4.6 s | 38 ms |
  | 20,000 packages | 0.3 to 0.8 s | not in ten minutes | 1.1 s |
  | 60,000 packages | 0.7 to 2.9 s | | 3.9 s |

  It now divides the clauses in two and looks where the ones that cannot hold together are.
  Where a problem has more than one core it keeps the clauses added first, which here are the
  jobs and what is frozen and installed: the reasons a person can act on. All 67 cases have the
  reasons they had.
- **Not built:**
  - The order in which a solution's packages are installed and removed, which is the engine's.
  - Saying why a package is held back: a solve with its newest version asked for, and the
    reasons it gives.
  - Removing what nothing needs any more.
- **TODO: a `replaces` method.** A fourth method, beside `depends`, `conflicts` and `provides`,
  by which a package says it takes the place of another of the same publisher. On an update the
  solver removes the old package and installs the new one, without a transitional package.
  To do:
  - Add `replaces` to the requirement methods in Design.md, with the same own-publisher rule as
    `provides`. It was left out of format version 1 (decided 2026-12-22), so it is a format
    version 2.
  - Define what the solver does: when the replacement is chosen, whether it needs the user's
    consent, and what happens to packages that depend on the old name without a `provides`.
  - Vectors for both.

### Layer 5: repository

- **Scope:** metadata in SQLite, channels, prune, yank, and fetch and publish over fs, HTTPS, S3
  and `ops://`, with locking.
- **Design changes:**
  - **Metadata is not signed** (change 2). Each header in it is verified by its own signature, and a
    fetched package must carry the header the metadata listed.
  - **Repositories are found through the discovery record** (changes 3 and 4). A trust list entry is
    a shorthand `publisher/reponame` or a full URI.
  - **Layered channels** (change 7). A repository entry names one or more channels. Today the
    channel is the URI fragment and there is exactly one, or none, which means every package.
    The channels are a union: the tree sees every package in any of them, and their order means
    nothing. A tree on `dev` and `stable` therefore gets the newer build of anything published to
    both. The list is a field of the trust list entry, not part of the URI.
  - **Two kinds of repository, by who holds the metadata:**
    - **Blob stores** (fs, HTTPS, S3, and others later): the metadata is a SQLite file published
      beside the packages. The publisher generates it locally and uploads it; the fetcher downloads
      it. Because it is unsigned, the client opens it read-only and treats its contents as
      untrusted until each header's signature has been checked.
    - **Repository servers** (`ops://`): no metadata is generated locally. The server keeps it. The publisher
      uploads packages and the fetcher asks the server's query interface.
- **Finishes:**
  - **A client keeps its own copy of a repository server's metadata** (decided 2026-12-23), as
    it does of a store's: a SQLite file in the tree's cache, refreshed and verified the same
    way, so that solving, listing and working offline are the same whatever a repository is
    behind. What goes to a server as an operation, and not as objects of a store, is what
    changes a repository: publishing, yanking and channels.
    - **Reading has no such place of its own yet** (issue 3, 2026-12-23). What changes a
      repository is asked of what opens its stores, which a server can answer for itself.
      What reads one, a refresh, a listing of all it has, fetching and getting a package,
      asks for the store and reads objects by their keys. When there is a server, reading
      is to be asked the same way as changing is, with the store as what answers unless it is
      said otherwise.
  - **The `ops://` repository type is not in this layer** (decided 2026-12-22). The fetcher and
    publisher are stubs in the Go orbital, which succeed and do nothing. The server they would
    talk to reads the old archive, does not answer signatures with its headers, and is to be
    rewritten in Rust once orbital is done: its client is written with it. Until then an
    `ops://` repository is refused, and says so. This layer keeps the two kinds of repository
    apart from what uses them: a refresh ends in the same metadata, by platform, whichever
    kind it came from. The rules for metadata are written so that the server can use them.
  - **Refresh** reports every failure as "no metadata" and returns success.
- **Vectors:** metadata files written by each side and read by the other; publish, prune and yank
  sequences; what a given list of channels makes visible.
- **Built in Rust** (2026-12-22), all of it but `ops://`: the metadata, with 37 cases in `metadata.json`; the
  store, in a directory and in memory; and a repository in a store: initialising, publishing,
  channels, yanking, pruning, `repair`, `gc`, `check`, refreshing and fetching, with tests of two
  publishers at once. Reading over HTTPS, with `ureq` and rustls. A server
  is verified against the machine's certificates, and against the list that comes with the
  program only on a machine that has none (decided 2026-12-22): that is what Go does on a
  machine that has them, it lets a company's own authority and its proxy work, and a bare
  container still works. S3 is to use the same. S3, with AWS's client behind the
  feature `s3`, which takes the crates from 166 to 276. Its tests that reach S3
  pass against the test bucket, `orbital-repo-test` in us-west-2, and are run by `live.yml`
  each night with the role the other libraries' workflows use. Checked by hand as well: with
  no credentials at all, a bucket is read as anybody may read it and is not written. A repository's address, and finding one from its shorthand with the
  records opki looks up, with 45 cases in `addresses.json`. The lookup itself is opki's and
  is not done here: this layer is given the records, as it is given trust and credentials.
  For the record type, orbital then used opki v0.2.0. It uses v0.4.0 since orbital v0.5.2.
- **Built in Go** (2026-12-22): all of it, in `repository` and, for S3, `repository/s3store`,
  with `modernc.org/sqlite` and AWS's client for Go. It passes the 37 metadata cases and the 45
  address cases, and its own S3 tests against the bucket. Checked between the two:
  - A metadata file each wrote is read by the other. Both files are with the vectors.
  - A repository in a directory that each wrote is refreshed, verified and fetched from by the
    other, and Go publishes to one Rust made. The Interop workflow of orbital-go runs this.
  - Not the same in both: what a reader keeps beside its copy to say which trust it was
    verified against. Each takes the other's for another trust and verifies again, which is
    slower and not wrong.
  - **Only metadata has a version** (decided 2026-12-22). An archive is written once, under a
    name with its version and build time, and `.ops` is empty, so neither is ever fetched
    again or written on a condition. In a directory, the metadata's version is the digest of
    the file, worked out when it is asked for. A reader keeps it beside its copy.
  - **A refresh verifies** (decided 2026-12-22). It is given the publisher's trust, as this
    layer is given a credential, and a header that does not verify is left out of the copy
    and reported, so that nothing above has to verify. What was verified against the same
    trust is not verified again, and a copy with something left out is tried again each time.
  - **`repair`** (decided 2026-12-22) takes out of the metadata every package whose archive is
    gone, or is another size. It goes one way: a lost archive is not looked for, and an
    unlisted one is not put in.
  - **`gc` and `check`** (named 2026-12-22). `gc` deletes the archives the metadata does not
    list, and only those last written before a time it is given, since an archive is written
    before the metadata that lists it and may be a publisher's that has not finished. `check`
    says what is not listed and what is listed and missing, and changes nothing.
- **Layout** (decided 2026-12-22):
  - `<root>/<os>-<arch>/metadata.db.zst`, and beside it the packages, as
    `<name>@<version>-<os>-<arch>.opkg`.
  - **The metadata is per platform, and not one file,** so that publishing for one platform does
    not wait on publishing for another. It is published compressed.
  - **A repository holds its publisher's packages only.** The URI ends in
    `/<publisher>/<reponame>`, a file name has no publisher in it, and publishing another
    publisher's package is refused.
  - **A row holds** the header, the signatures over it and the size of the archive. The header
    is verified at refresh, without the package, and a fetched package must carry that header.
- **Nothing takes the platform from the machine** (decided 2026-12-22), as in the Go orbital. A
  tree has a platform of its own, stated in `tree.pkl`, and `fetch` and `opkg build` take
  `--os` and `--arch`. So every operation on a repository is given a platform, the client's
  cache is by repository and platform, and metadata can be had for any platform. A platform
  given by flags is a valid pair, or an error: the Go orbital ignores one flag without the
  other.
- **Channels** (decided 2026-12-22):
  - **There is no "every package".** A trust list entry names at least one channel and so does
    a publish. The Go orbital shows everything to an entry without a channel, which gives a
    tree development builds by leaving something out.
  - A package is in a repository for as long as it is in a channel.
  - Membership is by platform: a release can be in `stable` for one platform before another.
  - A package can be added to a channel and removed from one. Removed from its last, it is
    gone, with its file.
  - A channel a repository does not have is reported at refresh, and is not an error.
  - The prune count is one number for a repository: each channel keeps the newest of that many
    builds of a name. Publishing a build older than those is not refused, as it is in the Go
    orbital.
  - A channel's name follows the rules of a package's name.
- **S3** (decided 2026-12-22):
  - **The client is AWS's own,** behind a feature, `s3`, since it is large and brings a
    runtime. It has the whole chain of credentials: the environment, profiles, SSO and roles.
  - **Nothing about the bucket is configured** (decided 2026-12-22). The URI is
    `s3://bucket/prefix/<publisher>/<reponame>`, and the region is found from the bucket each
    time. There is no region and no endpoint to set, so a store that only speaks S3 is not
    supported: this is for AWS. A URI with a query is refused. The Go orbital starts from
    `us-west-2`, which is dropped.
  - **Without a credential,** reading is anonymous and publishing is an error. That is only
    when the machine has none at all. One that has run out, or cannot be used, is an error,
    and is not taken for none.
  - **How it is used:** what is public is published to S3 by those who may, and fetched over
    HTTPS by everyone. What is private may be published and fetched over S3 alone. So the
    metadata is stored to be checked again each time and a package to be kept, for what
    serves a bucket over HTTPS.
  - **No lock.** The metadata is written only if it is as it was read, or only if there is
    none. A publisher that loses reads it again and does its work over, a few times at most.
  - **Publishing:** read the metadata, upload the packages that are not there already, write
    the metadata, and only then delete the files of what was pruned. What a failure leaves is
    files the metadata does not list, which harm no reader, and which `gc` deletes.
  - **Tested** against a bucket of our own, in CI, with the role the other libraries' workflows
    use, extended to it.
- **A repository is initialised** (decided 2026-12-22): its path is made, and if there is one
  there already it is emptied, of every platform. The Go orbital deletes at most 200 objects
  of an S3 repository when it does this, which is put right.
  - **What says a repository is there** is an empty file at its root, `.ops`. The publisher and
    the name are in the URI, so it holds nothing. S3 has no directories, and without the file
    nothing could tell a repository from a path that was mistyped: publishing where there is
    no `.ops` is refused. The Go orbital writes an empty object named for the directory.
  - **A credential is given to this layer** for each thing it does. Where one comes from is
    layer 8.
- **Yank and refresh** (decided 2026-12-22):
  - Yanking takes a package from every channel, which removes it and its file, and leaves a
    record: the name and version are not published again, and a tree that has the package can
    be told. A package removed by pruning, or taken from its last channel, leaves none.
  - A refresh fetches a platform's metadata only if it has changed: by ETag over HTTPS and S3,
    by size and time on a file system. The Go orbital fetches all of it every time.
  - It is for the tree's three platforms unless others are asked for.
  - Which headers have been verified is remembered, so one new package is one signature to
    check.
- **Carried over, with what was wrong put right** (decided 2026-12-22):
  - Packages are uploaded before the metadata that lists them.
  - A refresh that fails is an error. The Go orbital logs "no metadata" and returns success.
  - There is no publishing over HTTPS.
- **Turso, checked 2026-12-22** (0.8.4, with SQLite 3.54): each reads the files the other
  writes, and a read-only open leaves a file as it was. Against it: it writes WAL only, it
  fails at once on a database another process has locked where SQLite waits, its use of one
  database by several processes is marked experimental, as are `VACUUM`, `STRICT` and
  `WITHOUT ROWID`, and it brings 233 crates and an async API, where `rusqlite` with SQLite
  built in brings about 23. Not checked: the Go driver against Turso's files. **Decided
  2026-12-22: `rusqlite`, with SQLite built in, for now,** because of what follows.
  - **Several processes, checked the same day.** Without `experimental_multiprocess_wal` a
    second process cannot open a database another has open. With it, Turso processes share one
    correctly: eight writing at once lost nothing, a reader is not held up by a writer, a
    writer waits its turn, and a writer killed inside a transaction or between them, five times
    over, left a sound database.
  - **Turso and SQLite at once on one database destroy it.** Turso keeps its own file beside
    the database, `-tshm`, and does not take SQLite's locks. Two of each writing at once gave
    "invalid page type" and "file is not a database", and a file that fails its integrity
    check, in three runs of three. Eight SQLite processes doing the same lose nothing. One
    after the other, each closing first, is sound. So with Turso in Rust and SQLite in Go, a
    Go program and `ops` must never have a tree's database open together, and nothing in
    either would stop them.

### Layer 6: tree

- **Scope:** tree state and the tree registry in SQLite, the trust store as opki snapshots, the
  cache, the lock, the providers and the transaction.
- **Built, in Rust and in Go** (2026-12-22): the id of a transaction, with 24 cases; the
  registry of trees, with 18; the user's signing keys, with 8; and a tree's `tree.pkl`, with 25. A registry
  and a key store that each wrote are read and added to by the other, which orbital-go's
  Interop workflow runs. The setting for how many transactions can be reversed is called
  `reversible`, and is 5 unless a tree says otherwise. Opening a tree to read or to change,
  with its lock. **Root on a user's tree becomes the tree's owner** (decided 2026-12-22): the
  Go orbital lets root change any tree, and what root writes in a user's tree its owner
  cannot change afterwards. Refusing was weighed, and so was setting the owner of each file
  that is written, which every place that writes one would have to remember. `ops` becomes
  the user and group of the tree's root before it opens the tree, and the library, which
  only lets a tree's owner change it, has the function for that and does not call it
  (superseded the same day: the engine does it, for `ops` and for a program that embeds the
  library alike, where switching user is asked for. See layer 7). **Built since:** what is installed, in `state.db`, the paths that two packages
  cannot both have, and the record of transactions. Putting a package's files in a tree and taking
  them out. The trust list and the trust
  snapshots, in `state.db`. Beginning a
  transaction on a tree, doing it, taking it up again and abandoning it. The cache: where
  metadata and archives are kept in it, cleaning it and clearing it, with 11 cases. Reversing a
  transaction (decided 2026-12-22): one is reversed only while every package it changed is as
  it left it, and the reversal changes no other package, so the solver says whether the rest
  allow it and does not choose. That takes the place of "a request like another" below. Any
  transaction can be reversed, and `reversible` is how many can be without fetching. Refreshing
  a tree across its trust list (decided 2026-12-22): what is outside the tree is handed in,
  the lookup of a publisher's trust and the store of a repository, so that this layer does
  not use the network, and the resolver that reads DNS is added in layer 7. One repository
  that fails does not stop the others. With that, layer 6 is built.
- **Design changes:** how a tree stores the metadata of installed packages (change 5). Design input
  was needed before this layer was planned. It was decided on 2026-12-22: see "What is
  installed" below.
- **Finishes, and does not** (decided 2026-12-22):
  - **Transactions.** The Go orbital has a log and a set of phases, and nothing that reverses a
    transaction or takes one up again. That is built: see below.
  - **The `configure` phase and templates are not built.** They are placeholders in the Go
    orbital, where a phase is what an action is asked to do. Designed on 2026-12-30, with
    another meaning for the word: see "Templates and the configure phase".
  - **Root mode is dropped.** It was for a tree whose root is `/`, which the configuration
    accepts and nothing builds. A tree is now a path like any other, `/` among them, found by
    the registry or named with `--tree`, and what root owns is dealt with as above. With it
    goes the setting that says embedded, dynamic or root, and the file that only held it,
    `ops.conf.pkl`: the library is always given a tree, and it is the command line that looks
    one up.
  - **The `offline` security mode.** The schema accepts it and the decoder rejects it. opki's
    offline verifier with a saved trust snapshot provides it.
  - **Revocation** is opki's, through the trust snapshot: a key that is withdrawn stops
    verifying at the next refresh. Nothing more is built for it here.
  - **Provider switching is not built.** The Go orbital has one way to write a directory, a
    file and a symlink, each for Unix, and a note that switching is needed. It comes from zps,
    where an action could have more than one provider and the system decided which: a service
    had one for systemd and one for the rest. Orbital has no such action. See the TODO at the
    end of this plan.
- **Transaction ids** are millisecond KSUIDs (change 8), in the layout of the Rust crate
  `svix-ksuid` (decided 2026-12-22). Two transactions in the same second then still sort in the
  order they ran.
  - **The layout:** 20 bytes. The first four are the seconds since 2014-05-13T16:53:20Z, the
    epoch of the KSUID, most significant first; the fifth is the milliseconds of that second divided by 4, rounded down, so 0 to 249;
    the last fifteen are random. As text it is 27 characters of base62, as a KSUID is.
  - **Why this one.** It lasts until 2150 and is to 4 ms, which is more than is needed:
    the transactions of a tree are one at a time. Its first four bytes are a KSUID's, so what
    reads a KSUID reads the right second. The other that was looked at, `mksuid` for Go, which
    formae uses, counts hundredths of a millisecond from 2019 in six bytes and lasts until
    2108. The two have the same length and letters, and neither reads the other's time.
  - **Rust uses the crate, and Go writes the layout,** since no library for Go has it. Vectors
    hold the two to each other: a time and the random bytes give the text, and the text gives
    them back.
  - Not considered further: UUIDs, which are not wanted.
- **The trust list** (change 6) is stored here, as records in the tree's database: repository,
  priority, channels, publish URI, prune count, enabled flag. Trust snapshots fetched through opki are stored beside it, filled in
  automatically when a repository is added or refreshed. The Go orbital's `trust.db` and its
  manual import commands have no successor.
  - **Provider switching.** Marked as needed in the provider factory. It is not built: see
    "Finishes, and does not" above.
- **Installing and removing files, in full** (decided 2026-12-22, built in Rust and in Go). The
  Go orbital writes over whatever is at a path, takes an owner it cannot find to be root, and
  does not look at whether setting an owner or a mode worked. Now:
  - a file or a symlink that no package has is replaced, a directory that is there stays, and a
    directory with something in it where a file is to go refuses the package before anything is
    written;
  - owners are applied only in a tree that root owns, and a user or group the machine does not
    have is an error. **On a Mac the group `root` is `admin`** for every package: the Go orbital
    did that only for packages of the platform `all`, and gave the others the group with id 0;
  - set-user-id, set-group-id and sticky bits are applied where owners are, and nowhere else,
    as `tar` does;
  - a directory is removed only when it is empty and no other installed package has it;
  - a newer version's files are written before what only the older one had is deleted;
  - a failure to set an owner or a mode stops the operation.
- **Installing files** (decided 2026-12-22). The Go orbital writes a file in place, checks it
  afterwards, and sets the owner of a symlink through it. Now a file is written beside where it
  goes and renamed into place, so that a program that is running is never half written over,
  and an owner is set on the symlink itself and never on what it points at.

- **The registry of trees** (decided 2026-12-22). The Go orbital keeps a registry, a `current`
  symlink and the place its own binary is, which can each say something else, and covers for it
  with entries that are in no registry, `$virtual` and `$previous`. It also makes a tree at
  `~/.pel/ops/trees/default` without being asked. Now:
  - **Where:** `~/.config/orbital/trees.db` and, beside it, the symlink `current`, on macOS too,
    and under `XDG_CONFIG_HOME` where that is set. The directory is `orbital`, and not `ops`.
    A user's `PATH` has `~/.config/orbital/current/bin`.
  - **The first run adopts the tree `ops` is in.** When `ops` is run from a tree, which is when
    its own binary is at `<root>/bin/ops` and `<root>` is a tree, and there is no `trees.db`,
    one is made with one entry, named `default`, for `<root>`, and `current` is made to point
    at it. Where the binary is, is looked at for this and for nothing else (superseded
    2026-12-24: see the next point).
  - **A command acts on the current tree,** unless `--tree` names another, by its name or its
    path. Run from a tree the registry does not have, `ops` says so and names `tree add`: it
    does not act on that tree. **Superseded 2026-12-24** (v0.3.0): a command acts on the tree
    that is named, with `--tree` or `OPS_TREE`; or the tree the program's own file is in; or,
    for a program in no tree, the current tree; or that is `no-tree`. The symlink says which
    `ops` is run, since `current/bin` is on the `PATH`, and not which tree it acts on. See
    layer 9, and `Design.md` under "The registry of trees".
  - **The symlink is the one record of which tree is current.** The registry holds names and
    paths, and the current tree is the entry the symlink points at. It is put in place whole.
  - **No tree is made without being asked.** With no registry and not run from a tree, `ops`
    says there is no tree and names `tree init`.
  - **An entry whose tree is gone stays,** is shown as missing, and is not acted on. There are
    no entries that are in no registry.
  - **The commands:** `tree init <name> <path>`, which makes a tree, registers it and makes it
    current if none is, and refuses a name that is registered already before it makes
    anything; `tree add <name> <path>`, which registers a tree that is there and does not
    switch to it; `tree switch <name or path>`, which warns where the tree has no `ops` and
    says the line for the `PATH`; `tree list`; `tree forget <name>`, which leaves the files;
    `tree destroy`, which deletes them; and `tree config`. `ops apply` makes a tree too, and
    registers it: see layer 9.
- **Read-only, or writable** (decided 2026-12-22), as the Go orbital has it, which is kept:
  - Every operation is one or the other. One that only reads opens the tree's databases to
    read, takes no lock, and works for any user on a tree that root owns: what is in a tree
    can be read by everybody.
  - A tree is privileged when root owns its directory. A writable operation on one, by a user
    who is not root, runs itself again under `sudo` before it does anything. There is one
    process that does the work, and not one that fetches and another that writes: that was
    weighed, and is too much for what it gives.
  - The tree is found before that, and given to the second run by its path, so that root
    reads no registry. Root does not write in the user's directory.
  - The second run is given the user's environment, as now, since root does the fetching and
    a private repository needs the user's credentials. Once layer 8 is there, the first run
    can find the credential and give only that. Superseded the same day, under layer 7:
    nothing of the environment is carried to the second run, and what a user has for
    credentials once the program is root waits for the design that layer 8 was put off to.
  - **What a publisher does is not writable,** now that the keys are the user's: `opkg build`
    is the one that asked for it in the Go orbital, to sign, and takes nothing else from the
    tree.
- **What is installed** (decided 2026-12-22) is kept as the Go orbital keeps it, in `state.db`,
  with what was wrong put right: a row for each installed package with its whole manifest,
  signatures and all; a row for each path a package has, with the package and whether it is a
  directory, a file or a symlink, and no more; and a log of transactions.
  - A package is known by `publisher/name`. The Go orbital knows it by its name alone, so that
    two publishers' packages of one name take each other's place in the record. Two such may
    be installed side by side: what stops them is a path that both have.
  - A path that two packages have is a conflict unless it is a directory in both. The Go
    orbital lets a file lie where another package has a directory.
  - A package's record is written whole. The Go orbital opens and closes the database for
    each row.
  - Added: whether a package was asked for or brought in, which the solver ranks by; frozen,
    as something an installed package is and not a list of its own; the header beside the
    manifest, so that listing and solving do not read every list of files; and which
    transaction installed it.
  - **Transactions are there to be reversed,** and not to make the writing of files atomic:
    that is what the Go orbital meant by them, and has not built.
    - A transaction records what was asked for, and then each operation that was done to
      fulfil it, so that one can be pointed at by its id and reversed.
    - A transaction that did not finish is not finished or undone for the user: there is a
      command to try again, `transaction retry <id>`.
    - **What is recorded:** the jobs as they were asked, the policy and the time; each
      operation in order, with the package, whether it installs or removes, and whether it is
      done; and for a package that is removed, whether it was frozen and whether it was asked
      for, so that it can be put back as it was.
    - **Reversing is a request like another:** remove what the transaction installed and
      install what it removed, through the solver, which refuses with its reasons if
      something installed since needs what would go. It is a transaction of its own, which
      says what it reverses, and any transaction can be reversed, not only the last.
      Superseded the same day, as built: a transaction is reversed only while every package
      it changed is as it left it, and the solver says whether the rest allow it and does
      not choose. See "Reversing a transaction" at the head of this layer.
    - **While a transaction is not finished, nothing else writes to the tree.** A writable
      operation refuses and names `transaction retry <id>`, which takes up at the first
      operation that is not done. `transaction abandon <id>` closes one that cannot be
      finished as it stands, and leaves the tree as it is.
    - **Only what changes the packages is a transaction:** install, update and remove.
      **There is no `upgrade`** (decided 2026-12-22): `update` with no names updates every
      installed package, asked for or not, as in the Go orbital. The solver's `upgrade` job is
      how that is asked of it, and is not a command or a call of the library. Freezing, thawing and refreshing are not, as now.
    - **The tree keeps the archives that reversing needs** (decided 2026-12-22). The Go
      orbital keeps every archive it fetched until `cache clean` deletes them all. Now
      `cache clean` keeps the archives of what is installed and of what the last few
      transactions removed, and `cache clear` deletes everything. How many transactions is a
      number in `tree.pkl`, and 0 keeps nothing more than what is installed. Nothing is
      deleted without being asked.
  - **Virtual constraints stay as they are** (decided 2026-12-22): packages that a program
    which embeds the library says are there, which are taken as installed and frozen, have no
    files, and are in no database and not in `tree.pkl`. They are given when a tree is opened.
- **One database for a tree** (decided 2026-12-22): `state.db` holds what is installed, the
  transactions, the trust list and the trust snapshots. The Go orbital has the repositories in
  `tree.pkl` and the certificates in a `trust.db` of their own.
  - **It fits read-only and writable** because it holds no secret, so everybody may read it: a
    trust list entry names a credential and does not hold one, and the keys are the user's.
    What only reads opens it to read. Only what is writable changes it, and `refresh` is
    writable.
  - **What only reads does not verify,** and needs no trust: the copy of a repository's
    metadata that the tree keeps has only what was verified when it was fetched.
  - **A trust list entry:** the repository, by publisher and name; its address; whether it
    was added by its shorthand, so that it can be resolved again; where to publish, if that
    is elsewhere; its channels; its priority, where lower comes first; how many versions a
    publish keeps; whether it is used; and the names of the credentials to fetch and to
    publish with.
  - **A repository is in the list once.** To use another channel of it, the channel is added
    to its entry: a second entry for it is refused.
  - **A trust snapshot** is kept for each publisher, as opki writes it.
  - **A repository's metadata stays in files,** in the tree's cache, as layer 5 writes them.
- **`tree.pkl`** (decided 2026-12-22) holds the platform, the security mode, and how many
  transactions' archives `cache clean` keeps. A tree's own directory stays `.ops`: `tree.pkl`,
  `state.db`, `.lock` and `cache`, all of which everybody may read and the tree's owner writes.
- **Security** (decided 2026-12-22) is `default` or `offline`. The Go orbital has `none` too,
  and has `offline` in its schema and refuses it.
  - `default` verifies against the trust snapshots, and fetches one again from DNS when it
    has run out. If DNS cannot be reached then, that is an error, which names `offline`.
  - `offline` verifies against the snapshots the tree has, and does not use the network.
  - **A snapshot lasts as long as the publisher's DNS records say,** which is five minutes as
    opki publishes them unless told otherwise. So what is writable looks the publisher up
    again nearly every time, and needs DNS to do it.
  - **What only reads does not look anything up and does not fail for a stale snapshot.**
    `fetch` is the one that verifies: it uses the snapshot the tree has, and if that has run
    out it says so, and that the package may not verify as it would after a `refresh`. The
    library says the snapshot was stale, and the program says it to the user.
  - **`none` is dropped.** Nothing is kept or installed that does not verify.
- **Signing keys are the user's, and not a tree's** (decided 2026-12-22). The Go orbital keeps
  them in the tree, in `.ops/signing.db`, so that importing a key, building and signing all need
  to write to the tree, and go through `sudo` where root owns it. They move to
  `~/.config/orbital/signing.db`.
  - Nothing a publisher does then needs root: building, signing, publishing, channels, yanking
    and keys touch the user's files and a repository. What can need root is what changes an
    installed tree.
  - The keys are for every tree of the user, and are not lost with one.
  - The directory is the user's alone and so is the file: `0700` and `0600`, made so, and a key
    store that others can read is refused.
  - **Root does not write in the user's directory,** whatever else is decided about `sudo`.
  - In CI, a key and its certificate are imported from the environment into the user's
    directory, as the Go orbital's `ops setup` imports them into the tree, so that signing
    needs no tree. Built as `ops keypair import --env`, which the release workflow uses.
  - **What is kept for a key** (decided 2026-12-22) is the private key and its certificate. opki
    signs with the key alone, and the certificate is in DNS, so it is not needed to sign: it
    is kept to look at, since it says whose the key is and until when. The publisher is read
    from it, and a key that is not the certificate's is refused.
  - **A publisher has one key in the store,** since a user should have no more than one. To
    import another, the one that is there is replaced, and that has to be asked for.
  - **TODO: keys are not encrypted,** as they are not in the Go orbital: the file's permissions
    are what protect them. They should probably move into the credentials store of layer 8,
    with its backends.

### Layer 7: engine

- **Scope:** the public embedding API, which replaces `orbital.go`, `options.go` and `mgr`. It
  is what makes the layers beneath it one thing: to install is to resolve the names, solve,
  fetch, verify, and begin and do a transaction.
- **How the Go orbital is used** (read 2026-12-22). formae makes a manager for each command,
  with the tree it finds from where its own program is, the platform, its repositories and
  channel from its configuration, and whether to write and whether to use `sudo`. It calls
  `Ready`, `Path`, `Refresh`, `Install`, `Update`, `Remove`, `List`, `Available`, and
  `AvailableFor` to see whether there is a newer formae. pel-manager does the same from a
  fixed configuration. A third program uses the model and the archive and no wrapper. The
  larger `Orbital` with its parts is used by `ops` alone.
- **One object, `Orbital`, opened on one tree** (decided 2026-12-22). There is no second,
  thinner one in the place of `mgr`.
  - **It is opened with:**
    - the tree: a path, the current one of the registry, or the one the program is in;
    - whether to read, which is what it does unless told, or to change;
    - what a program that embeds the library says of a tree: the platform and the security
      for one that is made, and its repositories;
    - whether to switch user;
    - where to say what is happening, and who chooses when a short name is more than one
      package;
    - what reaches outside: the lookup of a publisher's trust, the stores, and later the
      credentials. These are the real ones unless others are given, which is how it is
      tested.
  - **What it does:**

    | Of | Calls |
    |---|---|
    | Changing packages | `propose`, `apply`, and `install`, `remove` and `update`, which are the two together |
    | Reading | `installed`, `info`, `contents`, `available`, and `status`: the build that is installed, the candidates, and whether there is a newer one |
    | Refreshing | `refresh`, which says what each repository gave |
    | Holding a package | `freeze`, `thaw` |
    | Transactions | `list`, `show`, `reverse`, which gives a proposal, `retry`, `abandon` |
    | The cache | `clean`, `clear` |
    | The trust list | `add`, `remove`, `update`, `list` |
    | The tree | `init`, `ready`, `path`, and applying a Treefile |

  - **There is no `upgrade`.** `update` with no names updates every installed package.
  - **Not in it:** the registry of trees, which is not of one tree and is a small type of its
    own; and building, signing, publishing and keys, which need no tree.
  - **Calls block** (decided 2026-12-22), as in every layer beneath. In Go each takes a
    `context`, which stops it.
- **A change is proposed, and then applied** (decided 2026-12-22). `propose` takes what is
  asked for and gives a proposal: the jobs, the operations in order, and what has to be
  fetched. `apply` takes a proposal, fetches and verifies the packages, and begins and does
  the transaction. `install`, `remove` and `update` are the two together, so what is shown
  beforehand is what is done. Reversing a transaction gives a proposal too.
  - **A proposal is not a transaction.** It is in no database and has no id. A transaction
    is always something a tree has recorded. The word is not "plan", which the Go orbital
    uses and which says less.
- **Whose the trust list is** (decided 2026-12-22) goes by how the tree is opened, since no
  setting marks a tree as embedded any more.
  - **A program that embeds the library says what its repositories are when it opens a
    tree,** as formae and pel-manager do. Each time the tree is opened to be changed, the
    trust list is made to be that list: what is missing is added, what differs is changed,
    and what is no longer said is removed. A tree opened to read is left as it is, and so is
    one with a transaction open, until the next time.
  - **`ops` says none.** It adds the default repositories once, when it makes a tree, and
    after that the list is changed only by what the user asks. As built: `ops tree init`
    makes a tree with no repository, and `ops` has no default of its own. A tree's
    repositories are added with `ops repo add`, or are a Treefile's, which `ops apply` makes
    the trust list be each time it is applied. Changed 2027-01-02: `ops tree init` adds the
    default repository, `platform.engineering/pel`, when it makes a tree, unless `--empty` is
    said, and `ops` has the default in one place.
  - **The library has no repository of its own.** The defaults were to be `ops`'s, handed in
    when a tree is made. As built, the default is `setup.sh`'s, in the Treefile it gives a
    new tree.
  - **Which repository is the default is not decided,** and waits for layer 9. The Go
    orbital's cannot be read by this one, so until its packages are published again it is a
    test repository, which does not exist yet. Decided 2026-12-23, in layer 9: the first
    default repository is `platform.engineering/pel`, read at
    `https://hub.platform.engineering/ops/platform.engineering/pel`. It is there, and is
    temporary.
- **Switching user is asked for when a tree is opened** (decided 2026-12-22), and is off unless
  it is. It takes the place of the Go orbital's `WithSudo`, whose name is not kept: pel-manager
  goes, and formae is changed to suit. It acts only on a tree that is opened to be changed:
  - a user on a tree that root owns: the program is run again as `sudo <the program> <the same
    arguments>`, in the place of the one that asked, so what follows the opening runs once, as
    root. Since 2026-12-24 it is run by its own file and told the tree, as `ops` says
    `--tree` and the path. Without the option that is `privileged`;
  - root on a tree that a user owns: it becomes the tree's owner and then opens the tree.
    Without the option that is `not-owner`.

  Layer 6 does neither and gives the two errors, as it does now: only the engine acts on the
  option, for `ops` and for a program that embeds the library alike. This takes the place of
  "`ops` becomes the user", under layer 6.
  - **`sudo` is the one in a place the system keeps it,** `/usr/bin`, `/bin`, `/usr/local/bin`
    and the like, or the one a program that embeds the library names. It is not looked for on
    `PATH`, as the Go orbital does: the user types a password into what is found. It is run
    as it is, without a shell.
  - **Another program in its place, `doas` or `run0`, is put off.** See the TODO at the end of
    this plan.
  - **Nothing of the environment is carried to the program that is run again.** The Go
    orbital ran `sudo -E` with `PATH`: the environment was for building packages, which no
    longer needs a tree, and `PATH` was to find the `pkl` binary, which is no longer run.
    formae's `FORMAE_PEL_ROOT` is for a build of formae that is not in a tree, and is a
    developer's to pass.
  - **One thing is said to the program that is run again: `PEL_NO_BANNER=true`** (decided
    2026-12-22), so that a program which printed its banner before the tree was opened does
    not print it a second time as root. formae sets this itself today and relies on
    `sudo -E` to carry it. The engine sets it for the program it runs, whatever the
    environment was, and it is the only variable it sets.
  - **What needs no tree is done as whoever runs it.** Somebody who builds or signs under
    `sudo` may mean to do it as root, and nobody is switched back. The key store is not used
    by a user it is not of, so root does not use or write a user's keys.
  - **To look at in layer 9:** the registry of trees is in the user's directory too, and
    where `sudo` keeps the user's home, root making or switching a tree would leave files
    there that are root's. Answered 2026-12-24: what `sudo` runs for somebody reads no
    registry and writes none, and the registry stays the user's. See layer 9. It has not
    been tried as root.
  - **To answer in layer 8:** a user who installs from a private repository into a tree that
    root owns is root by the time the repository is read, and what the user has for
    credentials, in their home or their environment, is not there.
- **Short-name resolution** (change 3). The library returns the candidates it found through the
  trust list. Confirming with the user is a hook the caller supplies, because a library cannot
  prompt.
- **Treefile** (change 6): a description of a tree that lists the repositories, the packages,
  and the os and arch. Applying one creates or updates a tree, and applying one to an empty
  path is enough to build the tree. It is in the library so that programs embedding orbital-go
  can use it too.
- **`tree.pkl` stays** as the tree's configuration file, holding the platform, the security
  mode and `reversible`. This is configuration and does not go in the database. Its list of repositories is what
  moved out.
- **The resolver that reads DNS** for a publisher's trust is here, behind a feature, so that
  the library can be built without it.
- **To consider: asking for a package by its metadata.** A request could name a metadata value
  as well as a package, `publisher/packagename/namespace.field=whatever`, to pick out a build
  by something like its commit. This would take the place of semantic versioning's build
  metadata, which versions no longer carry. It needs a text form that cannot be confused with a
  reference or a version, and a rule for what the solver does with it.
- **Acceptance for orbital-go:** the programs that embed the Go orbital, formae among them, can
  move to it. Today they import `mgr`, `ops`, `opkg`, `opkg/payload`, `platform`, `opm/tree`,
  `opm/records` and `opm/security` from it.
- **The order it is built in:**
  1. Fetching and verifying: what turns a solution into packages that can be installed, with
     the cache.
  2. `propose` and `apply`, and `install`, `remove` and `update`.
  3. What reads, and `status`.
  4. Short names, with who chooses.
  5. The resolver that reads DNS.
  6. Opening: what a program that embeds the library says, the trust list made to match,
     switching user, and making a tree.
  7. Treefile.

  All seven are built, in Rust and in Go, by 2026-12-23. What follows is the record as each
  was built. **Built first, in Rust and in Go** (2026-12-22): the first, getting the packages a change
  installs; of the second, proposing a change, applying it, and taking a transaction up
  again; the third, what reads; and the fourth, short names. **Short names** (decided
  2026-12-22): where one package has the name nobody is asked, where several have it
  somebody chooses, and without anybody to choose it is an error that lists them. A name to
  remove or update is looked for among what is installed alone. What is chosen is not kept.
  **A publisher's trust is found in two parts** (decided 2026-12-22): the roots by its name,
  and the certificates of a key that signs by the key, which a signature names. Layer 6 was
  built as if one lookup gave all of it, and its tests stood in for DNS with something that
  did. Now a refresh is told the keys that signed what a repository lists before it verifies
  any of it, looks up the ones the snapshot lacks, and verifies once; getting a package does
  the same for the keys that signed it. What stands in for DNS in the tests gives roots by
  name and a key's certificates by key, as DNS does.
  **The fifth, what is outside a tree as it really is** (2026-12-22): a publisher's trust read
  from DNS with opki's resolver, and a repository reached where its address says, in a
  directory, over HTTPS or in a bucket, with what the machine has for credentials. In Rust
  it is behind the feature `dns`, which is not on unless asked for, as `s3` is not; in Go the
  resolver is in a package of its own, `engine/dns`, and a bucket's store is handed in. It is
  tested with DNS answered from memory in the records opki publishes, and not against DNS
  itself. **Not done:** a repository that was added by its shorthand is reached at the
  address the tree has for it, and is not looked up again.
  **The sixth, Orbital on a tree** (2026-12-22): which tree, how it is opened, making one,
  the trust list made to be what a program says, switching user, and everything above as
  calls of one thing, `install`, `remove` and `update` among them. **Not done:** saying what
  is happening while a change is applied, which is not designed (done 2026-12-23: see "Saying
  what is being done" below); and running a program again under `sudo` is built and its
  command is tested, and it has not been run, which still holds on 2026-12-24.

  **The seventh, Treefiles** (2026-12-23). Decided the same day:
  - what a file leaves out of the platform is the machine's when a tree is made, so that one
    file serves every platform;
  - the trust list is made to be the file's repositories, as for a program that says its own;
  - **the file is the truth of the packages too:** what is installed and is neither listed nor
    needed by what is listed is removed. Nothing that stays is updated.

  How it was built: the solver has an option, that only what is asked for is to be there, which
  leaves out the rule that an installed name stays. It was first built in the engine, by
  solving with everything kept and then removing what was not needed, and that could not
  install a listed package that conflicts with an installed one the file drops. A frozen
  package that the file does not want is an error, and is not removed.
  **Not done:** a repository given by its shorthand, which waits for shorthands to be looked
  up at all; a short name for a package; and what a Treefile did to the trust list and the
  configuration is not recorded and is not reversed.

  **Saying what is being done** (2026-12-23). What opens a tree may give something that
  listens, and it is told each thing as it happens: a repository about to be refreshed and
  how that went; a package that was in the cache, one being fetched with its bytes as they
  come, and one that verified; and each operation of a transaction about to be done and done.
  Decided the same day: **what listens only hears.** It cannot stop what is being done; in Go
  that is what a context is for, and in Rust nothing stops a change yet. **Not done:** each
  file as a package is put in a tree or taken out, which is wanted and is in the TODO at the
  end of this plan.

  **Packages that are given as files** (2026-12-23): an archive at a path or at a URL is
  installed with what it needs, as the Go orbital does for a path, by a repository made for
  the purpose. Here its header joins what there is to install and the change asks for that
  build. Decided the same day: it is verified against its publisher's trust like any
  package, and there is no way to install what is not signed; its publisher need have no
  repository in the trust list; and a Treefile lists no files. **Not done:** a URL is
  fetched with what the machine has, and no credential, until layer 8.

  **What the Go orbital's commands did that this did not** (2026-12-23). Its command tree
  was gone through, and seven things were added: fetching a package to a directory without
  installing it, for any platform; a repository of the trust list read and changed by its
  name, which is publishing, yanking, channels and making one; what one repository has, for
  every platform and channel; destroying a tree; making a tree over another; checking an
  archive that is in no tree; and logging, through `log` in Rust and `slog` in Go. Decided
  that day: **destroying a tree takes out what its packages put there and its own directory,
  and leaves what else is in it,** where the Go orbital deleted the directory whole.
  **Not done:** a repository is changed with what the machine has for credentials, until
  those are designed.

  **A review of the API before the CLI** (issue 1, 2026-12-23) is worked through in the three
  steps it lays out. **The first, what was wrong, is done:** a store that is no repository is
  never emptied, and making a repository and emptying one are two things; a tree that may not
  be destroyed is not forgotten first; the trust list is put in place whole or not at all; an
  archive is no longer deleted with the change that removed it, so that a build published
  again in the meantime keeps it; a Treefile that a program made is held to the rules a file
  is read by; pruning that only takes a package from a channel is written; and two packages
  are not fetched to one file. **The second, what a program is given, is done:** a repository is named
  `publisher/reponame` and changed through a handle on one of the trust list; a tree is
  opened at a path, as the current one or as the program's own, and what reaches outside is
  made when it is first needed; what is asked to be installed is a package, a file or a URL;
  a proposal is read and not made; and what `Orbital` is made of is apart from it.
  **The third, the contracts, is done:** a store says outright what it answers, whether an
  object is absent, unchanged or found, and whether a write was made or lost; a key is
  checked once and a prefix is not a key; what reaches outside a tree is three things, each
  given apart, and a client is made once for a place; and every change to a repository is one
  loop, every archive is verified by one check, and a change reads what a tree has to choose
  from once. A repository is changed through its operations, which is where a repository
  server fits when there is one: nothing but the repository in a store answers them yet.

  Credentials, layer 8, are given to the first of these afterwards. Until then a repository
  is read with what the machine has.
- **For a program that embeds the library** (decided and built 2026-12-24, v0.6.0, in Rust and
  in Go). It was looked at how formae embeds the Go orbital, which is with code of its own to
  take the builds of a version together, to say which is newer, to tell a plugin from another
  package, to find that a refresh failed, and to say what an install did. Most of that the
  engine already made needless: a refresh reports its failures, errors have codes, a tree
  reads several channels, and a tree that is not there is one error. What was missing is
  added to `Orbital`, as plain values and not as a second type beside it:
  - **The releases of a package,** `releases`: the builds of one release taken together, each
    with its preferred build, which is the one an install would take and not the one built
    last; how each stands to what is installed; the newest; what an update would move to; a
    release by a version that was typed; and the newest that is at least a version. The cases
    are in `releases.json`, which has 18. `ops status` is this.
  - **Packages by what they are,** `Query` with `search` and `installed_matching`: by the
    metadata of a header and by text. What a plugin is stays the program's to say.
  - **Whose a file is,** `owner_of`, and `own_package` for the program that is running, so
    that a program updates itself without its own name written into it.
  - **What a change does to each package,** `changes` on a proposal and on what was applied:
    the version it had and the version it has.
  - **A configuration that is given,** `config` when opening: `tree.pkl` is not evaluated. So
    all a program gives is values, as the Go orbital's embedding was.
  - **Channels for one instance,** `channels` when opening: every repository is read in
    them, and nothing is written to the tree. What a repository has is kept for every
    channel, so nothing is fetched again.
  - **A version that is named is installed,** newer or older, and an update names none: a
    separate way to move a package to a release was written into the plan of this and taken
    out, since install is that.
  - **Not tried by a test:** `own_package` giving a package, which needs a program that is
    installed in a tree. `owner_of` is, with a file a package installed.
  - **Not done:** formae itself is not moved to this. That is a project of its own, and waits
    for formae and its plugins to be published in the new format: layer 10.

### Layer 8: credentials

**Put off, 2026-12-23.** A design was proposed that day: a Pkl file of named credentials, in
the tree's own directory and in the user's, read by the engine. It was not liked, and nothing
of it is built. Credentials, authentication and where keys are kept are to be designed
together and afresh: see the TODO at the end of this plan. What follows is what was written
before that, and is kept as what was thought, not as what is decided. Layer 9 was next, and
is built.

Added 2026-12-22, and put after the engine the same day. Until it is built, a repository is
used with what the machine has and no more: the engine gives layer 5 no credential. zps took a repository's credentials from its URI: `https://user:password@host`
was basic authentication and `s3://KEY:SECRET@bucket` was a pair of keys, with one URI to fetch
from and another to publish to. The Go orbital dropped that: it sends nothing over HTTPS, and
for S3 uses what the machine has, or nothing.

- **Scope:** where the secrets of a repository are kept and how one is found, with more than one
  backend. Layer 5 is given a credential for each thing it does and never looks one up: this
  layer is what looks.
- **Decided 2026-12-22:**
  - **A secret is not in a URI.** A URI is in `tree.pkl`, in what is logged and in the name of a
    cache file. A URI with a user in it is refused.
  - **A trust list entry names a credential and does not hold one:** one to fetch with and one
    to publish with. Without a name, what the machine has is used.
  - **The kinds:** for S3, what the machine has (the default), a named AWS profile, or keys; for
    HTTPS, and later `ops://`, basic or bearer.
  - **A value that is a secret** is written as redacted, and is in no error and no cache key.
- **To design:** the backends. The first is a file of the user's, `~/.config/ops/credentials.pkl`,
  refused unless only its owner can read it, in which a value may be read from the environment,
  which is how CI gives one. Others, such as the keychain of the operating system, come after.
  Also to decide: whether `tree.pkl` may hold a credential, and what `ops login` stores.
- **TODO: signing keys.** They are kept in `~/.config/orbital/signing.db`, not encrypted. A store
  with backends is where they belong: see layer 6.

### Layer 9: CLI and bootstrap

- **Scope:** the `ops` binary in Rust, packaging it with itself, and the release pipeline. No Go
  counterpart. Retiring pel-manager and moving what exists from v2 were here, and were moved to
  a layer of their own, the last, on 2026-12-23: they are serious work, and are done once
  `ops` is.
- **Status on 2026-12-24: built and released,** as v0.1.0 to v0.6.0. The notes below are in
  the order they were written, and where a later one changed an earlier one, the earlier one
  says so. What the command line is now:
  - **The commands:** `install`, `remove`, `update`, `freeze`, `thaw`, `plan`, `apply`,
    `transaction`, `refresh`, `cache`, `list`, `status`, `info`, `contents`, `tree`, `repo`,
    `publish`, `yank`, `channel`, `fetch`, `opkg`, `keypair`, `bootstrap` and `version`. On
    every command: `--tree`, or `OPS_TREE` in the environment, `--json`, `-y` or `--yes`,
    and `-v`. `version` is a command and not a flag (v0.2.0).
  - **Help and messages** (v0.4.0). The help lists the commands in groups. The help, and every
    error, warning and result message of the library and of `ops`, were rewritten in plain
    technical English, in Rust and in Go. Error codes, JSON and exit codes are as they were.
    The text form of a file conflict changed, and the `state.json` vectors with it.
    `ops status <package>` lists every version of a package and marks the one that is
    installed or frozen, and needs a package. Since v0.6.0 it lists one row to a release, and
    every build with `--builds`. `ops` calls itself the Orbital Package System (v0.5.0).
  - **`ops apply` is how a tree is bootstrapped** (v0.5.0). It creates the tree if there is
    none, sets its repositories to the Treefile's, refreshes, and installs and removes until
    the tree matches exactly. `ops apply -` reads the Treefile from standard input. A tree it
    creates is registered under `--name`, or the first free of `default`, `default-2` and so
    on, and the line for the `PATH` is said. A separate command for whoever sets a tree up,
    a `setup` or a `bootstrap` of that kind, was considered and dropped for this.
    `ops bootstrap` is the publisher's side: see below.
  - **Decided and left as it is** (2026-12-24): the layout of the cache,
    `.ops/cache/metadata/<publisher>/<repository>/<platform>.db` and
    `.ops/cache/packages/<publisher>/<archive>`.
- **Commands for the trust list** replace editing `tree.pkl` and replace the `pki trust`
  commands.
- **What the library says of a command is what `ops` calls it** (issue 3, 2026-12-23). The
  errors for a transaction that did not finish, and for a tree that is not registered, not
  current or not where it was, name the commands that put them right: `transaction retry`
  and `transaction abandon`, `tree init`, `tree add`, `tree switch` and `tree forget`. They
  are in `src/error.rs` and `src/tree/registry.rs`, and in orbital-go, and are kept in step
  with the commands as those are named.
- **What is said where there is no solution** (asked for and done 2026-12-23). The solver
  said which job could not be done by its place, "there is no solution: job 0", which is no
  use to a person. Each reason now has words as well as its one form: a job says what it
  asks, "a.example/app is to be installed", and where it is the only reason, that no package
  there is does that. The form the test vectors hold is as it was. In Rust and in Go.
- **TODO: list the GitHub Action on the Marketplace** (asked for 2026-12-24).
  [setup-orbital](https://github.com/platform-engineering-labs/setup-orbital) is released, as
  v0.1.0, and is not listed. It waits for this repository to be renamed from `orbitalv3`. The
  action names this repository in its README and in the workflow that takes `setup.sh` from
  its releases (`SOURCE` in `sync.yml`), so both change with the name, and then it is listed
  from the page of one of its releases.
  - **What the action is** (v0.1.0, 2026-12-24, used as `@v0`). It carries a copy of
    `setup.sh`, creates a tree from a Treefile that is written in the workflow, from a
    Treefile at a path, or from a list of `packages`, adds `<tree>/bin` to the `PATH`, sets
    `OPS_TREE`, and registers nothing. A daily workflow there takes `setup.sh` from orbital's
    newest release, by pull request. The release workflows of opki and of opkg-pkl use it.
- **Registering a tree that is created stays in `ops`** (asked 2026-12-24, decided
  2026-12-26: not to be done in the library). A tree that `ops apply` or `ops tree init`
  creates is registered, made current where none is, and the line for the `PATH` is said. A
  program that embeds the library gets the tree, its repositories and its packages from
  `apply_treefile` (`ApplyTreefile` in Go), and no registration. That is as it should be: an
  embedding program acts on one tree for each instance, which it is given, and has no use for
  a registry of names.
- **TODO: a new tree's repositories** (to look at again, 2026-12-23). `ops tree init` makes a
  tree with no repository, and `setup.sh` adds the default one after. To decide: whether
  `tree init` gives a new tree the default repository itself, or takes a flag that says which
  repositories it is given, or says that it is given none. The library takes them already:
  what a tree is made with can be given the repositories it begins with.
  - **Changed 2026-12-24** (v0.5.0), and still open for `tree init`. `setup.sh` no longer adds
    a repository after: it makes the tree with `ops apply` and a Treefile, which has the
    repositories. `ops tree init` still makes a tree with none, and what it should do is not
    decided.
  - **Decided 2027-01-02** (the user's decision), and built. `ops tree init NAME PATH` makes
    a tree that is ready: it has the default repository, `platform.engineering/pel` by its
    short name on the channel `stable`, and `platform.engineering/orbital` installed, for the
    tree's platform. `--empty` makes the tree with neither, as `tree init` did. It records no
    intent, and is all or nothing: see "The command line" in Design.md.
- **`setup.sh`** (decided 2026-12-21) is one of the release artifacts of `ops`. It:
  1. Fetches the signature records at `ops._sig._opki.<authority>`, with `curl` over
     DNS-over-HTTPS to a resolver that validates DNSSEC, and accepts the answer only when the
     resolver says it validated. It keeps the records for this platform and takes the one with
     the highest version.
  2. Downloads the binary from the record's `u`.
  3. Compares the binary's SHA-512 with the digest in the record, and stops if they differ.
  4. Runs `ops tree init`, asking the user for the path and offering a default. Superseded
     2026-12-24 (v0.5.0): it runs `ops apply` with a Treefile, which makes the tree. See
     "`setup.sh` as it is now" below.

  What follows from that:
  - **The script checks a digest, not a signature.** A digest in the publisher's DNSSEC-signed
    zone has the same root of trust as a certificate published there. The signature in the
    record is for `ops`, which on its first run checks itself again with full local validation.
    That check is not built: `ops` does not verify its own file. Looked at again on
    2026-12-24, it is not needed. A program cannot vouch for itself: one that had been
    changed would say that it had not. What stands between the publisher and the machine is
    the script's check of the digest, and after it every package, `ops` among them as it is
    put in the tree, has its signature checked against the publisher's keys.
  - **This is weaker than what `ops` does:** it trusts the resolver's operator and TLS to it,
    where opki validates the chain itself. `dig` against a public resolver also works but its
    answer can be forged on the network path, and `delv` is not usable everywhere.
  - **Resolvers that answer in JSON and report validation:** Cloudflare and Google, among
    others. **One is asked, and the other where the first gives no answer it validated**
    (decided 2026-12-23): they are not made to agree.
  - **The script is the root of trust,** so it should not be served only from the host the
    binaries come from. Being a release artifact puts it on GitHub, apart from the bucket.
    Where a person is told to run it from is the bucket all the same, since 2026-12-23:
    `https://hub.platform.engineering/get/orbital.sh`. The copy on GitHub is to compare it with.
  - **Run as `curl … | sh`,** the script has no terminal on its input, so it asks on
    `/dev/tty`, and takes the path and a "yes" as arguments for unattended use. It is a
    script for `sh`, and not for `bash` as was first written here.
- **Built on 2026-12-23:** `ops`, in the crate `ops` beside the library, with every command
  and `--json`, `--yes` and `--tree`; `ops/setup.sh`; and `ops/Opkgfile`, which packages `ops`
  with itself. Their rules are in `Design.md`, under "The command line".
  - **`setup.sh` installs `ops` into the tree it made, as a package** (decided 2026-12-23).
    The program it fetched and checked makes the tree, gives it the publisher's repository,
    refreshes it and installs the package of that same version, each with `--tree`. Nothing
    is put in the tree by hand, so what is there is updated as any package is. Superseded
    2026-12-24 (v0.5.0) in how: the steps are one `ops apply` with a Treefile. That `ops` is
    in the tree as a package still holds.
    - **The repository it gives the tree** (said 2026-12-23) is the first default one, which
      is temporary: read at `https://hub.platform.engineering/ops/platform.engineering/pel`,
      and published to at `s3://hub.platform.engineering/ops/platform.engineering/pel`.
      `--repo` or `OPS_REPOSITORY` says another. Its channel is `stable`.
    - **Where it makes the tree,** without being told, is `/opt/pel` (said 2026-12-23), which
      is root's: it is made with `sudo`, and then made the user's current tree by the user.
      Built in v0.3.0, 2026-12-24. Making `/opt/pel` with `sudo` has not been tried.
  - **`setup.sh` does not follow delegation:** it reads the records under the publisher's own
    name, which is said to it and is `platform.engineering` otherwise.
  - **Not run:** `setup.sh` against real DNS and a real download, and its installing of the
    package, since nothing is published; and installing, updating and refreshing through `ops`, which need a publisher in DNS.
    `setup.sh`, refreshing and installing were run with v0.1.0, the same day: see below.
- **`setup.sh` as it is now** (v0.5.1, 2026-12-24). It is run as
  `curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh`.
  - It finds the newest `ops` for the machine in the publisher's DNS, at
    `ops._sig._opki.<authority>`, over DNS-over-HTTPS with DNSSEC validated and a second
    resolver where the first gives no validated answer, downloads it over https, and checks
    its SHA-512.
  - The tree is at `/opt/pel` unless it is told where, with `sudo` where that cannot be
    written, and is named `default`.
  - It makes the tree with `ops apply` and a Treefile. For a new tree that is its own: the
    publisher's repository and the package `orbital` at that version. A tree that is there,
    with no Treefile given, keeps what it has, and `ops` is installed or updated in it.
    `--treefile FILE`, `--treefile -` or `OPS_TREEFILE`, which is a path or the Treefile's
    text, is always applied exactly.
  - It reuses a tree that is at the path, and refuses one this `ops` cannot read, such as a
    tree of the old orbital.
  - The whole script is one brace group, so a download that is cut off runs nothing.
  - **Options:** `--yes`, `--name`, `--path`, `--repo`, `--channel`, `--treefile`, `--version`,
    `--no-register` and `-h`. `--version` and `--no-register` came in v0.5.1.
  - **Environment:** `OPS_AUTHORITY`, `OPS_PACKAGE`, `OPS_REPOSITORY`, `OPS_CHANNEL`,
    `OPS_TREEFILE`, `OPS_VERSION` and `OPS_SETUP_RESOLVERS`, and `OPS_SETUP_ALLOW_FILE` for
    tests.
- **The release workflow** (written 2026-12-23, and run for every release since v0.1.0 that
  day) is `.github/workflows/release.yml`. It is started by hand, with the version, the channel
  and whether it is a dry run. It builds `ops` on a machine of each
  platform, `linux-x8664`, `linux-arm64` and `darwin-arm64`, packages and signs it with what it
  built, publishes the packages to the repository, publishes the programs alone and their
  signatures with `ops bootstrap publish`, creates the tag and the GitHub release, with
  `setup.sh` and the `.opkg` files, and
  publishes `setup.sh`. There is no `darwin-x8664`. With "dry run", which is what it does
  unless told otherwise, it builds, packages and signs, keeps the result as the run's
  artifacts, and publishes nothing. Its jobs, in order: `verify`, `build`, `publish`,
  `bootstrap`, `release` and `setup-script`.
  - **The signing key** is the signer's, in the secrets `OPS_PKG_CRT` and `OPS_PKG_KEY`.
  - **The repository is made once, by hand,** before the first release.
- **v0.1.0 was released on 2026-12-23,** the first, by the workflow, and what it published
  was tried: the three packages are in the repository and validate; a tree refreshed from it
  and installed `ops` from it; the three programs and their signature records are where
  they are looked for; and `setup.sh`, fetched from where it is published, found the
  program in DNS, checked it, made a tree and installed the package into it, on
  `darwin-arm64`. **Not tried:** any of it on Linux, withdrawing old versions, and a tree
  that root owns. On 2026-12-24 that still holds for the programs for Linux outside CI, and
  for anything as root or under `sudo`. Withdrawing has been done: see `ops bootstrap` below.
- **The releases since:** v0.2.0 on 2026-12-23, and v0.3.0, v0.4.0, v0.5.0, v0.5.1 and v0.5.2
  on 2026-12-24, each by the workflow. v0.5.2 takes opki v0.4.0 and pelz v0.2.0. The
  repository holds three packages: `orbital`; `opki`, v0.4.1; and `pkl`, 0.33.2, from the
  opkg-pkl repository, both since 2026-12-24.
- **`ops bootstrap`** (asked for and built 2026-12-23) publishes a program that is fetched
  before there is an `ops`: `bootstrap publish`, `list` and `remove`. It took the place, in
  the release, of building opki, copying to the bucket by hand and a script that withdrew old
  versions. Which platform a program is for is read from it, where it goes and where it is
  fetched from follow from that, and its version is the environment's. Its rules are in
  `Design.md`. It is in the `ops` crate, behind the feature `bootstrap`, which is on: it adds
  about 5 MB to the program, for a DNS provider's client.
  - **Tried:** listing what is published, from DNS, and a dry run over the three programs of
    v0.1.0, which lands where they are. **Not tried:** publishing and withdrawing through it,
    which the next release does. Every release since v0.2.0 has published through it, with
    `--keep 5`. Withdrawing was first done by the releases of v0.5.1 and v0.5.2, the sixth
    and seventh: looked at on 2026-12-24, DNS has the records of v0.3.0 to v0.5.2, fifteen
    of them, and the programs of v0.1.0 and v0.2.0 are gone from where they were fetched.
  - opki is now v0.3.0 in the library too. opki-go is as it was: nothing the library uses
    changed. Since v0.5.2 (2026-12-24) the library and `ops` have opki v0.4.0.
- **Which tree a program acts on, and `sudo`** (decided and built 2026-12-24). The tree that
  is named; or the tree the program is in; or, for a program in no tree, the current one. The
  symlink to the current tree is what puts a tree's programs on the user's `PATH`, and so says
  which `ops` is run: `ops` acts on the tree it is in. What is run again under `sudo` is the
  program's own file, told the tree, and asks no registry and writes none. The rules are in
  `Design.md`, under "The registry of trees". In Rust and in Go. Released in v0.3.0.
  - The tree is named with `--tree` or `OPS_TREE`. A program is in a tree when its own file
    is `<root>/bin/<name>` and `<root>` has a tree's configuration. Where none of the three
    gives a tree, that is `no-tree`.
  - The registry, `trees.db` and `current`, stays each user's. The first use of it by an
    `ops` that is in a tree takes that tree in as `default`.
  - `ops tree switch` takes a name or a path, warns where the tree has no `ops`, and says
    the line for the `PATH`.
  - **Not tried:** any of it as root, or under `sudo`: a tree that root owns, what is run
    again, and `setup.sh` making `/opt/pel`. What `sudo` is run with is not looked at by a
    test.
- **What a release that `setup.sh` can install took:**
  - **The program alone and its signature records** (written 2026-12-23, and run for v0.1.0
    that day). The
    workflow puts each platform's program at
    `s3://hub.platform.engineering/get/binaries/<platform>/ops@<version>`, and
    publishes its signature at `ops._sig._opki.platform.engineering` with `opki sig publish`,
    which needs the signer's key and nothing else of the PKI, and changes that one record set.
    Superseded in v0.2.0, 2026-12-23: `ops bootstrap publish` does both, and the release
    does not use opki. Where the programs and the records are is as said.
    - **The version is in where it is put** (decided 2026-12-23). With one place to a
      platform, a release would change what a record points at before the record says so, or
      after, and `setup.sh` would refuse the program for as long as the two disagreed. With
      the version in it, a release adds a program and a record, and nothing that is pointed
      at changes. `setup.sh` takes the record with the highest version for the machine.
    - **The old ones are withdrawn** (written 2026-12-23, not run). Each release leaves a
      program in the bucket and a record in DNS, and a record set holds about 70. After it
      publishes, the release withdraws every version older than the newest five: its records
      first, with `opki sig remove`, and then its programs. Since v0.2.0 that is
      `ops bootstrap publish --keep 5`, which has withdrawn v0.1.0 and v0.2.0.
    Not for a pre-release. It needs an opki that has `sig publish`: v0.3.0, released
    2026-12-23, which the workflow builds from source. Superseded in v0.2.0: the workflow
    builds no opki.
  - **TODO: opki as a package** (asked for 2026-12-23). Once there is a repository that works,
    opki is packaged and published to it as `ops` is, and whatever needs it installs it with
    `ops` and does not build it. There is a circle in it: the release of `ops` needs opki, to
    publish the program's signatures, before anything can be installed from the repository.
    So the first releases build opki from source, as now, and the workflow is changed to
    install it once it is published.
    - **Done 2026-12-24.** opki v0.4.1 is the package `platform.engineering/opki`, in
      `platform.engineering/pel`, for the three platforms. Its release builds and signs it with
      `ops` from the setup-orbital action, and publishes it. The circle is gone another way:
      since v0.2.0 the release of `ops` publishes the program's signatures with
      `ops bootstrap`, and does not use opki at all.
  - **TODO: where the program for Linux is built** (looked at 2026-12-23, and left as it is
    for now). It is built on GitHub's Ubuntu 22.04 machines, so it runs where the C library
    is 2.35 or newer. Ubuntu 22.04 gets security updates until about May 2027, but GitHub
    stops offering those machines on 2027-04-17, and they have been deprecated since
    2026-09-17. Before then it is moved. What was weighed:
    - the next machines, Ubuntu 24.04, which need a C library of 2.39 or newer;
    - building in a container of an older system that is still kept up, which needs an older
      C library and does not depend on what machines GitHub has. This is the one that was
      recommended;
    - building against musl, for a program that needs no C library. It is more work, since
      the cryptography, SQLite and zstd are built from C, it looks users up in the system's
      files only, and a fault in its C library is ours to release a fix for.
  - **The first default repository is there** (2026-12-23). It was made with `ops repo init`
    and its `s3://` address, in a bucket whose name has dots, which works. A tree that was
    given its `https://` address refreshed from it, with the publisher's trust looked up in
    DNS: it has no packages yet. Publishing a package to it is still to be tried. Done the
    same day, by the release of v0.1.0. On 2026-12-24 it holds `orbital`, `opki` and `pkl`.
- **The release publishes `setup.sh`** (asked for and written 2026-12-23) to
  `s3://hub.platform.engineering/get/orbital.sh`, which is where it is fetched from to be run:
  `https://hub.platform.engineering/get/orbital.sh`. It is the last job of the release
  workflow, and is not done for a pre-release.
  - **Not run.** It assumes the role that the repository's variable `AWS_RELEASE_ROLE_ARN`
    names, in the region `AWS_RELEASE_REGION` names: both were set on 2026-12-23. Whether the
    role can be assumed from the repository, and may write that object, is known when a
    release is made. Run with v0.1.0, the same day, and with each release since: the script
    is published there.
- **Finishes:** `tree init --os` and `--arch`, which are declared and never take effect; a `--json`
  output mode. Both are in `ops`.

### Layer 10: cleanup

Made a layer of its own on 2026-12-23. It is the last, and is not begun until `ops` is built
and released. No Go counterpart. `ops` is built and released, and on 2026-12-24 this layer is
not started.

- **Scope:** retiring pel-manager, and moving the trees and the repositories that exist from v2.
- **Retiring pel-manager.** `ops` takes its place (change 6). What pel-manager does today, and
  `ops` must do before it goes:
  - It is fetched by a shell script as a single binary and runs with no tree and no `pkl` installed.
  - It creates the tree at `/opt/pel` with two repositories built in, and takes a `--channel`,
    an `--install-path` and a `--yes` flag.
  - It installs, updates, removes and lists, with an interactive picker limited to `formae`,
    `orbital` and `pkl`.
  - `formae.sh` runs `pelmgr install formae standard`. A Treefile replaces this.
  - Where that stands on 2026-12-24: `setup.sh` is the script and `ops` the single binary,
    the tree is at `/opt/pel` unless told, and `setup.sh` takes `--channel`, `--path` and
    `--yes`. There is no picker. pel-manager's own script downloads a binary that it does
    not verify.
- **Migration from v2:** the trees that are installed, and the repositories and what is
  published in them, neither of which this orbital reads as they are.
  - **Known, and not done** (2026-12-24). A tree at `/opt/pel` on a machine with the old
    orbital, which is every machine with formae, is in the old format: the new `ops` cannot
    read it, and `setup.sh` refuses it. formae and its plugins are published only to the
    repositories of the old format.
  - **Repositories are not moved.** What is published is built and published again in the
    new format, by each package's own release, as opki and Pkl are already.
  - **Trees are upgraded where they are:** see below.
- **Upgrading a v2 tree** (designed and built 2026-12-28, released in v0.9.0). A v2 tree is adopted as it stands,
  and then updated by an ordinary transaction. No file of the tree is touched to adopt it, so
  it works with no network, keeps the versions it has, and is never half empty.
  - **What a v2 tree is.** Everything of it is in `.ops`, as in a v3 tree.

    | In `.ops` | Is | In the upgrade |
    |---|---|---|
    | `state.db` | a bbolt file, written with storm: the manifest of each installed package as JSON, which package has which path, what is frozen, and the transactions | read. The transactions are not kept |
    | `tree.pkl` | the platform, and the repositories, each a URI with its channel after `#` and a priority | the platform is read. The repositories are not |
    | `trust.db` | the publishers' keys the tree has | not kept: looked up again |
    | `signing.db` | keys to sign with, which were a tree's | not moved: see below |
    | `cache` | archives and metadata of the old format | not kept |

    A v2 manifest has the fields a v3 one has: the header's, and for each file its path,
    owner, group, mode, digest and size.
  - **The command** is `ops tree upgrade`, on the tree `ops` is asked about as any other
    command is. It changes a tree, so on one that root owns it runs again under `sudo`. A
    tree that is a v3 one already is said to be, and nothing is done.
  - **`setup.sh` upgrades a v2 tree it finds** where it now refuses it, after asking. This is
    how a machine is moved: the user runs a setup script that is built on `ops`.
  - **The steps:**
    1. **A v2 tree is known** by its `.ops/state.db` being a bbolt file and not an SQLite one.
    2. **It is read:** the installed manifests, what is frozen, and the platform.
    3. **What the update needs is had first.** The repositories are refreshed and the
       archives fetched and verified into a place of their own, before anything of the tree
       changes. What fails here leaves the v2 tree as it was.
    4. **It is adopted.** `.ops` is renamed `.ops-v2`. A new `.ops` is made, with every
       package the v2 tree had recorded as installed: its manifest, and whether it is
       frozen.
    5. **It is updated,** by the transaction any update is. A package that was published
       again in the new format was built later than the one adopted, so it is a newer build
       and the update takes it, by the rule there is. Files are put in the place of the old
       ones, and what only the old one had is taken out, as for any update.
    6. **It is registered** in the user's registry, as a tree that `setup.sh` makes is.
  - **Decided:**
    - **`ops` reads bbolt, to read only.** A reader of the file format, and of what storm
      keeps in it, is in `ops` and not in the library. Nothing writes the old format.
    - **The repositories are overwritten.** A v2 tree's repositories are not carried over
      or looked up: the upgraded tree is given the new ones, those of the Treefile that
      `setup.sh` was given or has built in. An address of the old format is at another
      place in the new one, and nothing says where.
    - **What was asked for** is not in a v2 state, and every adopted package is recorded as
      asked for (decided 2026-12-28). It cannot be worked out from what depends on what: a
      plugin depends on the program it is for, so that program, which is the one the user
      asked for, would be taken for a dependency. As it is, nothing is taken out for not
      being needed. What was a dependency stays until it is removed by name.
    - **What is adopted is trusted as it stands.** The old `ops` verified it when it was
      installed, and its files are in the tree already. It is verified by this `ops` when
      it is updated, as any package is.
    - **A package that is not published in the new format stays adopted,** and works, since
      its files are where they were. It is updated when it is published. `ops list` has it
      as any other.
    - **An upgraded tree keeps what it had.** The upgrade is not an `apply`: where a
      Treefile is given, its repositories are the tree's and its packages are installed
      where they are missing, and nothing is removed for not being listed. So a plugin that
      was installed into the tree as a package, and that the Treefile does not name, stays.
    - **What is in a tree and in no manifest is left where it is.** None is expected: a tree
      has what was installed into it as packages. The plugins a user of formae adds by hand
      are in the user's home directory, which formae reads beside the tree, and the upgrade
      has nothing to do with them.
    - **The state has no mark for what was adopted,** so the schema is as it is and
      orbital-go needs nothing. `.ops-v2` is the record of what the tree was.
    - **Signing keys are not moved.** They were a tree's and are now the user's. The
      upgrade says so where `signing.db` has any, and names `ops keypair import`. They stay
      in `.ops-v2`.
    - **Going back** is to delete `.ops` and rename `.ops-v2` back, and is whole only until
      step 5 changes a file. After it the files are the new packages', and the old state no
      longer says what is there. `.ops-v2` is left for the user to delete.
    - **No Go counterpart.** A program that embeds the library is given a tree that was
      upgraded, and upgrades none.
  - **formae is moved by its setup script** (decided 2026-12-28). formae embeds the old
    library and reads the tree itself, to update itself and for its plugins, so a formae of
    the old library cannot read an upgraded tree. Nothing is built into formae for this. The
    user runs a setup script built on `ops`, with a Treefile that names formae: it upgrades
    the tree, and the update of step 5 puts a formae built on the new library in the place
    of the old one. So before a tree with formae can be upgraded, formae and its plugins are
    published in the new format, and that formae is built on orbital-go. Moving formae to
    the new library is a project of its own, as said under layer 7.
  - **To find out when it is built,** and not known on 2026-12-28:
    - whether the digests of a v2 manifest are of the algorithm the v3 state takes, and
      what is done if not;
    - whether every v2 manifest keeps the rules a v3 one has to: a name, a version or a
      requirement that v3 refuses has to be dealt with and not stop the upgrade;
    - how the platform is read from the old `tree.pkl`, whose schema is not the one `ops`
      has: by evaluating it against the old schema, or by reading the two fields plainly.
  - **The order of the work:**
    1. The bbolt reader and what storm keeps, tested against v2 state files kept in the
       tests. **Built 2026-12-28,** in `ops/src/v2`, and asked for by no command yet.
       - The files the tests keep are written by `ops/tests/v2/gen`, a Go program that
         uses the storm and bbolt the old orbital did, with records of the old orbital's
         types: one for each size of page bbolt chooses, 4096 and 16384, and one with
         nothing in it. A real tree's state is not kept in the tests, since it names what
         is installed on somebody's machine. It is read by two tests that are run by hand,
         on the file `OPS_V2_STATE` names.
       - A real state was read with it: of 8 MB, with pages of 16384 bytes, and 11
         packages.
       - **What a real v2 manifest was found to have,** for step 2: a file's digest is
         SHA-256 as bare hex, where v3 has `sha512:` and its digest; `requirements` and
         `metadata` are `null` where there are none; a license may be one v3 takes as it
         is (`Apache 2.0`); a group may be `admin`; there are two fields of the old
         orbital's own, `Priority` and `Location`; and the signature is an action of the
         old shape, which v3 cannot verify.
    2. A v2 manifest as a v3 one. **Built 2026-12-28,**
       in `ops/src/v2/adopt.rs`.
       - **Each file is read where it is in the tree** (decided 2026-12-28), and what is
         recorded is the SHA-512 and the size of what is there, so that the state says what
         the tree has. One that is not there is not recorded, and one whose size is not
         what the old orbital wrote is recorded as it is: the user is told of both. The
         old SHA-256 is not checked against.
       - **A signature is not carried over.** An adopted package has none.
       - **What the old orbital wrote its own way is read:** `null` for no requirements and
         no metadata; a requirement's name without a publisher, which is the package's own;
         a version with Go's zero time for a build time, which is one with none. A group of
         `admin` stays as it is written: the old orbital wrote it into what it kept on a
         Mac, where this one applies it when it installs and keeps `root`.
       - **What this orbital does not take:** text of the header is put right, with control
         characters taken out and what is too long cut. A requirement that is none is left
         out, and said. A name, a version, a platform or an action that is none stops the
         adoption and names the package: a tree is adopted whole or not at all.
       - **A real tree was adopted with it,** to read and nothing written: 11 packages and
         2,158 paths, with nothing to say of any.
    3. Adopting: steps 3 and 4, and going back where step 3 fails. **Built 2026-12-28,** in
       `ops/src/v2/upgrade.rs`.
       - **What the tree is to be is made beside what it is.** A tree of its own is made at
         `.ops-upgrade` in the tree, with the platform, the repositories that were given,
         and every package recorded. It has no files: it says what the tree it is in has.
         Being a tree, it is opened as one, so its repositories are refreshed and what an
         update needs is fetched into its cache by what any tree uses. Then `.ops` is
         renamed `.ops-v2` and `.ops-upgrade/.ops` is renamed `.ops`: what was fetched is
         in the tree's cache, and the update fetches nothing.
       - **What fails before the renames** leaves the tree the old orbital's, and what was
         staged is thrown away. A repository that cannot be refreshed is such a failure.
         Where the second rename fails the first is undone.
       - **A tree is known** by the first bytes of `.ops/state.db`. A tree that was
         upgraded before, with `.ops-v2` still there, is refused.
       - **The platform is read from the two lines of the old `tree.pkl`,** and nothing is
         evaluated. What it does not say is the machine's, as it was for the old orbital.
         A Mac with an Intel processor is refused: this orbital has no such platform.
       - **An adopted package is recorded by no transaction,** so none can be reversed to
         take every package out. The first transaction of an upgraded tree is its update.
       - **Tried on a copy of a real tree, as its owner,** against the repository that is
         published to: 11 packages staged, 2 archives fetched, adopted, and the update
         moved `orbital` from 0.2.8 to 0.8.0 and `pkl` from 0.31.0 to 0.33.2 and fetched
         nothing. The `ops` it then had listed all 11, and the 9 that are not published in
         the new format stayed as they were.
       - **The old orbital's lock is held** from before the old state is read until the
         tree is adopted (added 2026-12-28): the lock on `.ops/.lock`, which is the kind
         the old orbital takes. A tree that an old `ops` is changing is not upgraded, and
         is said to be in use.
    4. `ops tree upgrade`, and the update of step 5. **Built 2026-12-28.**
       - `ops tree upgrade [FILE]` takes a Treefile, as `apply` does, `-` for standard
         input. One with no repository is refused: the packages are updated from them. It
         asks before it does anything. The Treefile's `security` and `reversible` are the
         tree's, and its platform is not looked at: the tree's is what it was.
       - After the tree is adopted it is opened as any tree, every package is updated,
         and what the Treefile lists and the tree does not have is installed, as a second
         transaction. Nothing is removed. Then the tree is registered, as one that `apply`
         makes is, by whoever asked: what `sudo` runs registers nothing.
       - **A tree that root owns** is upgraded by running again under `sudo`, which is
         decided before the Treefile is read, so that one on standard input is read by
         what runs again. The library's own way of running again is for a tree it opens,
         and an old tree cannot be opened, so `ops` does it here with what the library
         has for it. **Not tried.**
       - **Tried on a copy of a real tree, as its owner:** 11 packages kept, two updated,
         one that the Treefile listed installed, and the tree's own `ops` then listed 12.
         Run again, it says the tree is a current one and does nothing.
       - The tests run no upgrade to its end, since one needs a publisher's keys, which
         are looked up in DNS: they have what is refused, and that a repository that
         cannot be refreshed leaves the tree as it was.
    5. `setup.sh` upgrades the tree it finds, and takes the Treefile for it. **Built
       2026-12-28.**
       - It knows a tree of the old orbital by the same four bytes of `.ops/state.db` that
         `ops` does, read with `od`, and looks for them before it asks `ops` to read the
         tree. Until now it told an old tree by `ops tree config` failing on it, which it
         does not always: the configuration of an old tree that lists no repositories is
         one this `ops` reads, and the script then took the tree for its own and failed
         later. A test found this.
       - It says what upgrading does and asks, on the terminal, unless `--yes` was said.
         With nobody to ask it stops and names `--yes` and `--path`.
       - Then it runs `ops tree upgrade` with the Treefile it would have applied: its own,
         of the publisher's repository and the `ops` package, or the one it was given.
         Under `sudo` where the tree is not the user's to write, as for a tree it makes.
       - `ops tree upgrade` takes `--name`, as `apply` does, for the name the tree is
         registered under.
       - **Not tried by hand:** the script downloads the `ops` that is released, and the
         one that is released has no `tree upgrade`. It is tried when one that has it is
         released. A test runs the script on an old tree with the `ops` that was just
         built, as far as the upgrade refreshing its repository.
    6. Tried on a copy of a real v2 tree, as the user and as root.
       - **As the user, 2026-12-28, with v0.9.0:** the setup script that is published, run
         on a copy of a real tree that its user owns. With nobody to ask and no `--yes` it
         stopped and changed nothing. With `--yes` it fetched `ops` 0.9.0, upgraded the
         tree, kept 11 packages and updated two, and the tree's own `ops` listed them. With
         `--no-register` the user's registry was not written.
       - **As root, 2026-12-28, with v0.9.0:** the same script, run by the owner of the
         machine on a copy of the real tree that root owns, under `sudo`. It went well.
       - **Seen, and put right 2026-12-28:** with `--no-register` the script said what
         `ops` printed along the way after what it printed at the end, since it kept the
         one to take a line out of it. It now passes each line on as `ops` says it.
- **Last step:** archive pelx and pel-manager once the migration is complete.

### After layer 10 was begun: what a tree is told, 2026-12-29

Built in Rust and in Go together, and not released when this was written. Both are to be
released as v0.14.0, and **from here the two repositories carry the same version**, so that
the same number is the same behaviour and the same vectors: orbital-go passes over 0.13.

- **A Treefile takes properties** (decided with the user, modelled on formae's forma). They
  are the members of a class named `Props` in a Treefile that extends the schema.
  - **Not as formae does it underneath.** formae's forma fills its properties in from external
    properties, by amending itself. `pklr` cannot do that yet: it has no `toTyped`, and a
    module that is amended as a value is a `Dynamic`. So whoever applies a Treefile asks it
    what its properties are, and writes the values into a module that amends it. The
    Treefile's own types check them, and it reads nothing.
  - **Each property is an option of the command,** as formae has them, and one with the name
    of an option of `ops` is an error (the user's decisions).
  - **The class is named `Props`,** since `pklr` finds a class by its name and not through a
    value of it. To be looked at again when `pklr` can. **Looked at 2026-12-30, on `pklr`
    9.0.1,** where all that was reported is mended: the class is found through `properties`
    and has any name, the schema's two functions are written as they would be for Pkl, a
    property's type is told from its type alone and one that is none of the four is given no
    value, and an error says its line and column. **Left as it was:** the values are still
    written into a module that amends the Treefile, and not read by the Treefile as formae's
    forma reads them. That could be done now, but it is no less to keep, it is tested as it
    is, and nothing given is evaluated this way.
  - Reported to `pklr` on the way, as jdx/pklr 601 to 611 (609 and 610 apart): no place in an
    error of evaluation, three things it takes that Pkl refuses, and what it lacks of
    `pkl:reflect`, `toTyped`, `filterIsInstance`, and amending a module as a value.
- **A tree's database is version 2,** with a table `config` of namespace, name, type and
  value (the user's design). A database of version 1 is read as it is, and made version 2
  when it is opened to be changed. An orbital from before does not open one of version 2.
  - `properties` is the values the tree's Treefile was applied with. One that is not given
    again is the one that was kept. A sensitive one is not kept, and that is warned of.
  - `tree` is what the tree itself is.
- **`tree.pkl` is gone** (the user's decision), and what it said is the namespace `tree`. A
  tree is opened with no Pkl, which is what a Go program that embeds orbital-go gains: it had
  to carry Pkl or be told the configuration, and neither is so any more.
  - **Nothing is migrated** (the user's decision: nobody uses it yet). A tree that does not
    say what it is in its database is as a new tree is, for the machine it is on.
  - A directory is a tree by its database, and not by a file beside it.
  - `Open::config`, `open_given` and their like in Go are removed, with nothing left for them
    to do.
- **`reversible` is `history`** (the user's name). It is how many of the last transactions
  keep what they removed in the cache, and never was whether a transaction could be
  reversed.
- **`ops cfg show`, `set` and `unset`** are how what a tree is told is seen and changed, and
  `tree config` is gone (the user's decisions).
- **A tree keeps the Treefile it was applied with,** as `.ops/Treefile`, and `apply` with no
  path applies it (the user's design).
  - `apply` does not look for a `Treefile` where it is run from any more.
  - One that imports files beside it is not kept: a copy of it alone does not say what it
    says. It is told by evaluating the copy.
- **Not done:** `setup.sh` and the setup-orbital action pass no properties on, which is put
  off: see the TODO list. Nothing of
  this was run on a tree that root owns by a test. **Tried by the user, 2026-12-29,** with the
  `ops` that was built and not yet released: a Treefile applied by root to make a tree, and
  then applied to it again by the user from standard input, which runs `ops` again under
  `sudo`. It went well.

### A tree's intent, 2026-12-30

What v0.14.0 has did not go far enough (the user's judgement): a tree kept the one Treefile
it was last applied with, as a file. Worked out with the user before it was built, and built
in Rust and in Go together. The rules are in `Design.md`, under Treefiles.

- **A tree keeps its intent,** what the Treefiles applied to it evaluated to, in its
  database, in the place of `.ops/Treefile`. The database is version 3, and nothing is
  migrated (the user's decision, as for `tree.pkl`).
- **`ops apply FILE` is exact, `ops apply --layer FILE…` lays over, and `ops apply` alone
  makes the tree what its intent says** (the user's design). `ops intent show` writes the
  intent out as a Treefile, and `ops intent clear` forgets it: `clear` and not `reset` (the
  user's word).
- **Intent is only what Treefiles said** (the user's decision): what is installed or added
  by hand is no part of it.
- **A layer acts on the tree with what the layer says,** and not with all of the intent:
  what was removed by hand since is not brought back by laying something else over. `ops
  apply` alone brings it back. (Decided here, in the building.)
- **The Treefiles are kept with the intent, as they were written** (the user's decision,
  after the other ways were looked at). It is what lets `ops apply --channel beta` work
  with no Treefile, as v0.14.0 had it: every Treefile of the intent is evaluated again.
  - What a property was given cannot be traced through to what it came to, since Pkl says
    nothing of where a value came from, and to try values and look for them in what comes
    out is wrong for anything that is computed. A property with few values could have every
    outcome recorded, but not one that is a string or a number. So the function from values
    to intent that is recorded is the Treefile itself.
  - A Treefile that imports files beside it is marked, and is not evaluated again.
    `pklr` can say what a file imports, so they could be kept with it: but `pkl-go` cannot,
    and the two are to do the same.
- **Properties are one set for the tree** (the user's decision), and their values are
  recorded with the intent for what is built later, templates among it. A sensitive one is
  not recorded: what needs a secret later is to have it by a reference to a credential.
- **What was given is still in `config`'s `properties`,** as the user designed it, and what
  each came to is in the intent: so no mark of which were given is needed.
- **`ops tree upgrade` records no intent** (the user's decision, 2026-12-30, after it was
  tried by hand). It keeps every package the old tree had, and its Treefile need not list
  them: with the Treefile as the intent, `ops apply` alone would remove them.
- **Tried on a tree that root owns** by the user, 2026-12-30, with the `ops` that was built
  and not yet released: a Treefile laid over the intent by a user, which runs `ops` again
  under `sudo`, and the intent shown and cleared. It went well.
- **The setup script gives a Treefile's properties to `ops apply`** (2026-12-30): what
  follows a `--` is passed on as it is, since the script cannot know a Treefile's properties
  before it has an `ops` to ask. The action takes them as `name=value` lines. This is the
  gap that was left on 2026-12-29. To have `ops` write installers is still not done.
- **The setup script is left as it is** (the user's decision, 2026-12-30). On a tree that is
  there, with no Treefile, it installs `ops` by hand, which is no part of the intent: it
  could lay its own Treefile over the intent with `--layer`, and is not to.

### Templates and the configure phase: decided 2026-12-30, not built

Worked out with the user before any of it is built, from the spike of 2026-12-28 and from
what zps did, whose source was read for it. Until it is built `Design.md` says what is, and
this says what is to be.

- **A phase** is a part of what a command does to a tree, and there are two (the user's
  decision). The word is in no code of this orbital, so it is free: in the Go orbital it was
  what an action is asked to do, which is not this.
  - **Apply** builds the base: packages are fetched, verified and unpacked. It is what there
    is today, and needs the repositories.
  - **Configure** makes what was built ready to run: it does each package's configure
    actions, which are templates, and later others. It needs the tree and the machine, and
    nothing else: so a tree is built on one machine and configured on another, where the
    memory and the processors are not the same.
  - **An action is of one phase.** A directory, a file and a symlink are of apply, and a
    template is of configure.
- **Configure is asked for** (the user's decision), as in zps: `ops configure [PACKAGE…]`,
  and `ops apply --configure` to do it after. `ops plan configure` says what would be
  written. Nothing is configured for not being asked.
- **A template is a file the package installs,** as in zps, and the package says of it in
  its Opkgfile: a `name`, the `source` it is at in the tree, the `path` it is written to,
  and the mode and owner of what is written. So configuring needs no archive.
  - **A template is named `.otpl`** (the user's decision, 2026-12-30), as in
    `share/app/server.conf.otpl`. It is how they are named, in what is written of them and
    in what is shipped, and nothing holds a template to it.
  - **A package's template is always a file** (the user's decision, 2026-12-30): its text
    is not said in the Opkgfile, as it was not in zps. Text in the file that names it is a
    Treefile's alone, which has to be one piece of text to go where it goes.
  - **The syntax is the spike's:** `<%= expression %>`, `<% for / when / local %>`,
    `<%# comment %>`, and what is between is Pkl. A template is made into a Pkl module and
    evaluated. What makes it one is text for text, and is held to shared vectors.
  - **Evaluating one reads nothing:** not the environment, and no file but the module that
    types a namespace.
  - **A mistake is said with the line of the template,** which `pklr` 9 made possible, and
    Pkl does already.
- **What a template reads** is four things, each by a name:

  | Name | Is |
  | --- | --- |
  | `cfg` | what the tree was told, by namespace: `cfg.app.port` |
  | `pkg` | the package the template is of: its name, publisher and version |
  | `tree` | the tree: its root, operating system and architecture, and what the properties of its Treefiles came to |
  | `sys` | the machine, as it is found when it is configured |

  zps had `env` and `cloud`, and neither is carried over (the user's decision): the
  environment is whoever ran the command, and the cloud is a request to the network.
- **Configuration is namespaces of the `config` table,** free to use, as zps had them and as
  the table is already (the user's choice, of three that were shown). A package had no
  configuration of its own in zps, and has none here.
  - **A Treefile says them** in a `config` block, by namespace. A namespace a Treefile says
    is exactly what it says when it is applied, and a layer adds to it and replaces within
    it. One that no Treefile says, set by `ops cfg set`, is left as it is.
  - **`tree`, `properties` and `sys` are not a Treefile's to say,** nor a package's to type.
  - **A package may type one namespace:** its Opkgfile names the namespace and a Pkl class
    the package installs, which gives each setting its type, its default and what is said of
    it. What the tree was told is then held to it, and what it was not told is the default.
    One installed package types a namespace: a second that would is refused when it is
    installed.
  - **A namespace that is not typed is held to nothing,** as in zps: a setting that is not
    there is found when a template that reads it is evaluated.
  - **`ops cfg set` records, and configures nothing.**
- **Profiles are not carried over** (the user's decision). In zps a namespace had its values
  once for each named profile, each of them whole, and `--profile` chose one when
  configuring: for the environments a tree was configured for, and it was not recorded which
  was chosen. Here that is a property of the Treefile, which says only what differs, and is
  recorded: `ops apply --profile prod --configure`, with no Treefile, evaluates the tree's
  Treefiles again. What is lost is to choose with `configure` alone where a Treefile imports
  files. To be looked at again if that is needed.
- **`sys` is what the machine is,** in a namespace of `config` that is read and not set, so
  that `ops cfg show sys` is what a template will see. It is found again each time a tree
  is configured, and is a short list that is the same in Rust and in Go.

  | Name | Is |
  | --- | --- |
  | `cores` | the machine's logical processors |
  | `memory` | the machine's memory |
  | `cores_limit` | the processors a container is held to, which may be a part of one: not there where it is held to none |
  | `memory_limit` | the memory a container is held to: not there where it is held to none |
  | `cores_usable` | the lesser of the two, as a whole number, and at least 1 |
  | `memory_usable` | the lesser of the two |
  | `hostname` | the machine's name |
  | `fqdn`, `domain` | the machine's name with its domain, and that domain, as the machine's own files say them, with nothing looked up (asked for by the user when it was built) |
  | `os`, `os_version`, `arch` | the system that is running, which need not be what the tree is for |

  - **The limits are Linux's cgroups,** of either version, read from the files they are:
    the cgroup the process is in, and the least of what it and those above it are held to.
    Both read the files themselves, since what Rust and Go say of processors is not the
    same. What a container is promised and not held to, as Kubernetes has it, is not to be
    read from inside one.
  - **A template sizes itself by the `_usable` pair,** which is right on a machine, in a
    virtual one and in a container.
- **A tree's own templates** are in its Treefile (the user's idea), by package and name:
  one of a name the package has is in its place, and another is added, and says where it is
  written. Every one is of a package, and is rendered and removed with it. One for a
  package that is not installed is passed over when the tree is configured, and that is
  said.
  - **Its text is `source`, a file beside the Treefile, or `text`, in the Treefile,** one
    of the two. A file is read by `ops` when the Treefile is applied, not by Pkl, which
    still reads nothing, and is recorded with the intent: so a Treefile that names one is
    evaluated again from the tree, as one that imports is not.
- **What is written is the package's.** It is in the tree's record of who has which path,
  so a path two would write is found, and it goes when the package does.
  - **Its digest is recorded when it is written,** since it is in no archive: `ops tree
    verify` says where one is not what was written, and `ops tree repair` writes it again.
  - **One that was changed by hand is written over** (the user's decision). What is to be
    different is said in the configuration.
- **Where it fails:**
  - **Everything is evaluated before anything is written** (the user's decision), where zps
    went on past a template that failed. One that cannot be evaluated writes nothing.
  - **The packages stay installed.** Which are not configured is recorded, the command
    fails, and `ops configure` is run again.
  - **A transaction that is reversed does not reverse it.** What is written follows from
    the packages, the configuration and the machine, so it is configured again.
  - **Packages are configured in the order they depend,** for what comes after templates.
- **In Go** the tree and the engine have no Pkl, so what evaluates a template is given to
  them, as what evaluates a Treefile is.
- **A new kind of action is a change to the format:** a package with a template needs an
  `ops` that knows one, and an older one is to refuse it and not pass it over. To be
  settled when it is built.
- **Built in three steps,** each of which is released alone:
  1. `sys`, and a Treefile's `config` block. **Built 2026-12-30.**
  2. What makes a template a Pkl module, and `ops configure`, with what is written
     recorded, verified and repaired. **Built in Rust 2026-12-30.**
     - **The format's version is as it was.** A package with a template is refused by an
       older `ops` as one with an action it does not know, when it is installed: what a
       repository says of its packages is their headers, so an older one reads the
       repository still.
     - **`pkg.version` is the release,** without when it was built.
     - **Packages are configured in the order of their names,** and not of what they
       depend on, which is put off until an action needs it: a template's does not.
  3. A tree's own templates, and properties that are given when a tree is configured
     (the user's decision, 2026-12-31, to do the second here and not after). **Built in
     Rust 2026-12-31.**
     - **A file a Treefile names is kept in the tree's database,** in a table that
       version 4 was given before it was released, so that such a Treefile is evaluated
       again: which giving a property when a tree is configured needs.
     - **Left for later (the user's decision, 2026-12-31):** taking away what a template
       wrote follows a symbolic link that was put above it by hand after it was written.
       Writing refuses one; removing and verifying do not look. Also noted and left: what
       is looked for and the write are two steps, and a package's own files are put
       through a directory that is a symbolic link, by design.
     - **Clashes are looked for with what templates wrote,** and not only with what
       packages have: where a template of the tree's alone writes is in no package.
     - **A property is marked `@Runtime`,** and is then an option of `ops configure`,
       where no other property is. The tree's Treefiles are evaluated again with what
       is given, and only what the tree is told and what the properties came to is
       taken: where anything else would differ it is refused, and what would is said.
       One that is marked sensitive too is refused. `ops apply` gives every property
       still.
     - **Not in it:** one command that configures and then runs a program in its place,
       for what a container starts with. It needs a design of its own (the user's
       judgement), and is with the review of containers below. Until there is one, what
       starts a container is a script that configures and then runs the program.
     - **A package typing a namespace is put off** (proposed here, 2026-12-31, and not
       yet answered by the user): properties are how what a tree is told is given, and
       they have their types. To be looked at again if a package is found to need
       defaults of its own.
- **Not in this:** secrets, which wait on credentials (layer 8), and actions of configure
  other than templates, a service among them.

## Pkl in one place

**Changed 2026-12-24** (orbital-go v0.7.0): what a program embeds has no Pkl in it. In Go,
`tree` and `engine` imported `schema`, so every program that used them was built with libpkl
and cgo, though it evaluated nothing. Now they evaluate no Pkl and import nothing that does:
a tree is opened with its configuration given, or with a loader that reads it, and the new
package `treefile` is where a Treefile and a `tree.pkl` are evaluated. `treefile`, `opkgfile`
and `schema` are built with libpkl as before. A job builds and tests the rest with no libpkl,
no tags and no cgo, and fails where Pkl is among what `tree` or `engine` is built with. It was
tried with a program that imports the engine alone, built with cgo off, on a tree with `ops`
in it. Rust needs no such change: `pklr` is Rust, and is behind a feature. What follows is as
it was written, and holds for the packages that evaluate Pkl.

Decided 2026-12-22. Each implementation uses Pkl in one module, `schema`, which has the Pkl
modules and evaluates a file against them. Reading an Opkgfile and reading a `tree.pkl` both go
through it, and each says only what its file may read.

- **In Rust** the module is the crate's own, and the evaluator is `pklr`.
- **In Go** the package is the only one that imports `pkl-go`, and **orbital-go is built with
  libpkl and no other way:** with the tags `libpkl` and `libpkl_static`, cgo, and libpkl where
  `pkg-config` finds it. Without the tags the package does not compile, and says why. It no
  longer runs a `pkl` command where there is no library. Every job of orbital-go's CI has
  libpkl, from the cache or built, and runs on `linux-x8664`, `linux-arm64` and
  `darwin-arm64`.
- So opening a tree is the same in both: `Tree::open` and `tree.Open` read `tree.pkl`
  themselves.

## TODO once every layer is done

- **Credentials, authentication and where keys are kept: the major one** (put off
  2026-12-23). It is one design, and is not made yet. Until it is, a repository and a
  package at a URL are reached with what the machine has and no more. What it has to answer:
  - how a private repository is read and published to, over HTTPS and in a bucket: what a
    credential is, where it is kept, and how one is found for a repository;
  - how somebody is authenticated, to a repository server, `ops://`, when there is one, and
    what a login is and keeps;
  - what a web server's "forbidden" means to a reader that gave no credential (issue 3,
    2026-12-23). Today it is taken for "not there", since what serves a bucket says it of an
    object that is missing to a reader that may not list. So a private repository that is
    read without a credential is `no-such-repository`, and not `access-denied`;
  - where a signing key is kept. Today that is `~/.config/orbital/signing.db`, not encrypted;
  - what a user has for any of these once the program is root, on a tree that root owns;
  - what is already in place and may change with it: a trust list entry names a credential
    to fetch with and one to publish with, a Treefile's repository does too, a URI with a
    user in it is refused, and layer 5 takes a credential it is given for HTTPS and S3.

- **A review of how this meshes with containers, once templates are done** (asked for by
  the user, 2026-12-30): a look for rough edges, and a design of how properties are handed
  to a container that was built from a Treefile when it is started. The image is to be
  built from the Treefile, and how it is built is not the question yet: what `docker run`
  is to look like is, and it is to be as seamless as can be.
  - **A container that is started is configured, and nothing is applied to it** (the
    user's decision, 2026-12-30). What was first thought of, giving the Treefile's
    properties again and evaluating it again, would make the tree what the intent then
    says, packages and all, which a container is not to do when it starts.
  - **Properties are how a container is told** (the user's decision, 2026-12-30, in the
    place of what was thought of the same day: that properties be of when an image is
    built, and that a container be told what templates read directly). A property that may
    be given when a container is started is marked, `@Runtime` say, and the others are of
    when the image is built and are refused when it is started. So what an image takes is
    one list, with each one's type and what is said of it.
  - **To be given one is not to apply.** The Treefiles the image was built from are
    evaluated again with what is given, and of what they then say only what the tree is
    told, and what the properties came to, is taken: and the tree is configured.
    - **Where anything else would change,** the packages or the repositories, it is
      refused, and what would change is said. So that a property that is marked changes
      only what templates read is held to, and is not only meant.
    - The same is looked for when the image is built, so that a Treefile that marks a
      property the packages follow from is found then.
  - **A container is given them as what follows the image's name, and no other way** (the
    user's decision, 2026-12-30): `docker run image --port 8443`, and `args` in Kubernetes.
    A property is an option already, so its name is the one it has, and `--help` there
    says what the image takes.
    - **What was looked at and is not taken:** a file that is mounted, a directory of
      them, and the environment, each of which was thought of the same day; standard input,
      which nothing that runs containers gives when one is started; and what is asked of
      the network, which configuring is not to do. What a container is held to, and what it
      is named, are `sys` already.
    - **What follows from it:** a property that is given so is a string, a number or a
      Boolean, since those are what an option is. And it is seen by whoever lists what is
      running, so a secret is not given so: one that is marked both to be given when a
      container starts and as sensitive is to be refused, until there is a way for a
      secret.
  - **One command configures and then runs a program in its place,** so that the program
    is what the container runs.
  - **What fits already:** `sys` is the container's when it is started, its limits among
    it, and configuring reads no repository.
  - **To be refined:**
    - a Treefile that imports files beside it, which is not evaluated again from the tree:
      whether what it imports is kept with it, or it takes nothing when it is started;
    - a secret, which waits on credentials;
    - a tree that is read-only, and a user that is not root: where what is written, and
      the record of it, go;
    - what evaluating costs each time a container is started.
  - **Building an OCI image from a Treefile with `ooci`** (open questions, 2026-12-31):
    - **Merging `/etc/passwd` and `/etc/group`:** `ooci` reads `/etc/passwd` and `/etc/group`
      via `Owners` (`Layout::read_file` + `Owners::new`) and stays out of user synthesis.
      Orbital needs to decide how non-root users are declared (e.g., in the Treefile or an
      image block), whether unknown users in packages fail unless declared or are
      auto-allocated, and how Orbital merges new users into a base image's `/etc/passwd` and
      `/etc/group` before emitting them as layer entries.
    - **Extended attributes (file capabilities) and device nodes:** deferred until an actual
      package needs them (e.g., `CAP_NET_BIND_SERVICE` via PAX `SCHILY.xattr.*`). Container
      runtimes mount `/dev/*` themselves, and `.opkg` manifests currently have neither.
    - **Container tree layout and layering:**
      - Whether the Orbital tree inside a container lives under a tree prefix (e.g.
        `/opt/pel`, preserving `.ops/` so `ops configure` with `@Runtime` properties works
        at startup and avoiding distro `/bin`/`/lib` collisions), is rooted at `/` (using
        `ooci::Paths` to resolve base-image symlinks like `lib -> usr/lib`), or is
        configurable with a chosen default.
      - Layering strategy: one deterministic layer per package plus a top layer for rendered
        templates and tree metadata (maximizing blob reuse and `PublishOptions::copy_from`
        across images), collapsing overflow layers only if a tree approaches Linux
        overlayfs's ~127-layer ceiling.
- **Saying that what a template wrote is stale** (put off by the user, 2026-12-30). Looking
  at a tree holds what a template wrote to what was recorded when it was written: so a file
  whose template, or what the tree was told, has changed since is not found, since it is as
  it was written. `ops plan configure` says it would change. To have it found without
  evaluating anything, a digest of each template's text and of what it read would be
  recorded beside the digest of what it wrote, and the three compared.
  - With it goes this: putting a tree right configures a package again, with what it is
    told now. So where one file a template wrote is damaged and what the tree was told has
    changed, the package's other files are written anew too, and none is put back as it
    was.
- **The `configure` phase and templates** (decided 2026-12-22). A package would carry
  templates, and configuring would write files from them and what the tree is told. The Go
  orbital has the phase and the place for them, and neither does anything. **Designed on
  2026-12-30:** see "Templates and the configure phase". Not built.
- **Actions that depend on the system,** such as a service, and with them choosing the provider
  of an action by what the system has, which zps did and the Go orbital only notes. It is worth
  nothing until there is such an action.
- **A `replaces` method,** version ranges, and the `ops://` client: each is under its layer.
- **A list of a publisher's issuers in DNS, in opki** (noted 2026-12-22, to look at again).
  opki publishes a publisher's roots under its name, and each other certificate under its
  key, so an issuer is found only from a signer's certificate, and a signer only from a
  signature. With the issuers listed beside the roots, everything but the signers would be
  had from the publisher's name. It is a change to opki and to its records.
- **Becoming root by something other than `sudo`** (put off 2026-12-22): a setting for the
  program that is run, for a system that has `doas` or `run0` and no `sudo`. To change a tree
  that root owns with no terminal to ask in, from a desktop program or an agent, would take a
  service that runs as root and is asked to do the work, which is a design of its own.
  What is run again is told not to print its banner by a variable that is set on `sudo`'s
  command line, before the program: `doas` does not take one there (issue 3, 2026-12-23).

- **Saying each file as a package is extracted** (asked for 2026-12-23). What listens to a
  tree is told of packages and operations, and not of the files of one. It is to be told of
  each file as it is put in the tree and as it is taken out, so that `ops` can show them. The
  events can have more kinds added without breaking what listens.

- **Reaching outside a tree from a program that is asynchronous** (issue 2, put off
  2026-12-23). What looks a publisher's trust up, and each store in a bucket, drives a tokio
  runtime of its own, and tokio panics where one is driven from a thread that is running
  asynchronous tasks. Until this is done, such a program calls Orbital from a thread for what
  blocks, which the documentation of both says. Nothing that is built or planned is such a
  program: `ops` is not, and a Go program uses orbital-go. To do, when one is:
  - One thread, with one runtime, that what reaches outside owns and its stores in buckets
    share. What is asked is sent to it and waited for, so nothing is driven from the thread
    that asks.
  - Reading from a bucket gives what it reads back in parts, since what it writes to cannot
    be handed to another thread. That path is to be tried against a real bucket.
  - Whether Orbital on a tree can be handed from one thread to another, which it is believed
    it cannot, is looked at with it: a program that is asynchronous has to make it on the
    thread it is used on otherwise.

- **A package given by a URL that has a query** (issue 3, to look at again, 2026-12-23). A
  URL to a package is taken to end in the file's name, so one with a query or a fragment is
  refused: a download link that is signed, from a bucket or from a server in front of one,
  cannot be installed from. To take one, the query is a secret that has to be kept out of
  what is said of the URL, in errors and in what is logged, and the name of the file is no
  longer the end of the URL. Whether it is wanted is to be decided first.

- **An index of a package's channels** (issue 3, 2026-12-23). A repository's metadata keys
  the channels a package is in by the channel and then the package, so finding the channels
  of one package looks at every row. It is another index in the file, which is a change to
  what both implementations write, and is made with the next change to the metadata's
  format and not on its own.

- **Moving from the first default repository to one behind the repository server** (asked for
  2026-12-23). The repository a new tree is given, and that `setup.sh` installs `ops` from,
  is a temporary one to begin with: a store, in a bucket or on a web server. Once the
  repository server is rewritten and `ops://` is built, the default is to be a repository
  behind it. To do then:
  - what `setup.sh` and a new tree are given is the new address;
  - trees that have the temporary one are moved to the new one, by `ops` and not by hand,
    with the packages they have installed left as they are;
  - the temporary one is kept, read-only, for as long as an `ops` that knows only it may
    still be in use, and then taken down.
- **A Treefile's properties, given to the setup script and to the setup-orbital action**
  (put off 2026-12-29, the user's decision). `ops apply` takes each property as an option of
  its name. `setup.sh` and the action take none, so a tree that either makes is made with the
  Treefile's defaults, and is given other values afterwards, with `ops apply` and the
  options, or `ops cfg set properties.<name>`. To look at again:
  - **The script passing on what it does not know** to `ops apply`, as options by their
    names. It has options of its own, `--channel` among them, which a property may well be
    named: it would have to learn the Treefile's properties to refuse one that is, as `ops`
    does, and `ops` has no command that lists them for a program yet.
  - **The action** has to declare its inputs, so it would take the properties as lines of
    `name=value` in one input.
  - **Or `ops` writing an installer for a Treefile** (the user's thought): a script, for
    `sh` or for the Ion shell, that is made for one Treefile and so has its properties as its
    own options, with what the Treefile says of each as its help. That would take the place
    of teaching one script every Treefile. Not designed.
- **`ops tree init` and the setup script as one path** (to look at again, 2027-01-02, the
  user's decision to leave them apart for now). Both make a tree with the default repository
  and `ops` in it, and they do it two ways. `ops tree init` adds the repository and installs
  the package, as `ops repo add` and `ops install` would, and records no intent. `setup.sh`
  applies a Treefile that says the same repository and package, and the tree keeps it as its
  intent. To look at again:
  - **Whether `ops tree init` should make a tree exactly as the script does,** by applying
    the same Treefile and recording its intent, so that the script could call
    `ops tree init` and the two are one path.
  - **What differs today as a result:** `ops apply` with no Treefile, on a tree the script
    made, replays its Treefile; on a tree `ops tree init` made it says there is no intent.

## Still to decide

- **How orbital-go evaluates Pkl.** This is decided, on 2026-12-22, and is kept here as it
  was written: what holds now is under "Pkl in one place". Checked on 2026-12-22 against
  `pkl-go` 0.15.0 and Pkl's documentation:
  - `pkl-go` binds libpkl when it is built with the tag `libpkl` (or `libpkl_static`). That needs
    cgo, which the choice of `modernc.org/sqlite` otherwise avoids, and finds the library with
    `pkg-config`. Without the tag it runs the `pkl` binary, as before.
  - libpkl is not published. It is built from Pkl's source with Gradle and Java 21, cannot be
    cross-compiled, and is about 100 MB. Nobody here has built it.
  - So "no `pkl` binary" costs little in Rust and much in Go: whoever builds orbital-go that way
    needs cgo and a libpkl we build and host for each platform.
  - **Decided 2026-12-22: orbital-go evaluates Pkl with `pkl-go` built against libpkl, linked
    statically.** A program then has Pkl in itself and needs no `pkl` and no library at run
    time, at the cost of about 100 MB.
    - Pkl is in a package of its own, `orbital-go/opkgfile` (and the same for `tree.pkl` in
      layer 6), so the rest of orbital-go is Go alone. Without the tags `libpkl` and
      `libpkl_static` the package runs the `pkl` command; `opkgfile.InProcess` says which a
      program was built with. Superseded the same day, under "Pkl in one place": the package
      is `schema`, it is built with libpkl and no other way, and there is no `InProcess`.
    - **libpkl is built by us,** from Pkl's source, for `darwin-arm64`, `linux-arm64` and
      `linux-x8664`, which are the three targets Pkl's build has that we support. It took 4
      minutes on a Mac. orbital-go's CI builds it on a runner of each kind and keeps it in the
      cache. For a release it has to be kept somewhere that lasts, which is not done.
    - **Checked on `darwin-arm64`:** the 61 Opkgfile vectors pass with the library linked in,
      and the test program runs with nothing on its `PATH` and depends on no library but the
      system's. The two Linux builds are checked by CI and not otherwise.
    - **The versions go together.** `pkl-go` 0.15.0 is tested against libpkl 0.33.1, which is
      what is built. Against 0.33.2 it does not compile as it is: the C header changed.
    - Homebrew has a libpkl for `darwin-arm64`, as a shared library alone, which is no use for
      a static link.
- **The open questions in Solver.md,** which belong to layer 4.

## Risks

- **Coupled releases.** Nothing is published to crates.io; consumers use git dependencies. Once
  opki depends on pelz, a pelz tag has to exist before opki can pin it, and each Go port's changelog
  has to say which pelz-go it follows.
- **opki is on the critical path twice:** once to adopt pelz and once for the two new records.
- **Consumers of the Go orbital.** formae and others import it today, and nineteen formae plugins
  carry it as an indirect dependency. They stay on v2 until layer 7 is done in Go. It is
  done, and orbital-go is released as v0.4.0. They have not moved: what they install is
  published only in the old format, and moving it is layer 10.
- **Two SQLite implementations.** Turso in Rust and a SQLite driver in Go must agree on every file.
  Cross-read vectors are the check. Turso is the younger of the two and is not SQLite's own code.
  Superseded 2026-12-22: Rust uses `rusqlite` with SQLite built in, and not Turso, so the two
  are SQLite's own code in Rust and `modernc.org/sqlite` in Go. The cross-read vectors stay.
- **The existing behaviour is untested.** The Go orbital has four unit tests and runs none in CI.
  The vectors for every layer are written from scratch.
