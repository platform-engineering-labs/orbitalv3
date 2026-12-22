# Plan: Orbital in Rust, then orbital-go

Written on 2026-12-20, revised on 2026-12-21. Nothing here is implemented yet.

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
   situations. The design input for this is still to come.
6. **Orbital bootstraps its own trees, and pel-manager is shut down.** This includes a Treefile
   that lists the packages to install, among other things.
   - **A tree's repositories become database records,** managed with CLI commands, and no longer a
     list in `tree.pkl`. These records are the trust list. An entry is a repository, given in
     shorthand or in full, its priority, its channels, a publish URI, a prune count and an enabled
     flag.
   - **Keys are fetched automatically through opki.** Nobody imports certificates by hand.
   - **The default repositories are added when a tree is initialised.**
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

| Layer | What it is | Rust | Go |
|---|---|---|---|
| 0 | Shared library | `pelz` | `pelz-go` |
| 1 | Model: names, versions, requirements, platforms, headers, manifests, actions | `orbital` | `orbital-go` |
| 2 | opki additions: the discovery and bootstrap records | `opki` | `opki-go` |
| 3 | Archive: the `.opkg` format, build, read, validate, sign | `orbital` | `orbital-go` |
| 4 | Solve: pool and the osat encoding | `orbital` | `orbital-go` |
| 5 | Repository: metadata, layered channels, discovery, fetch and publish | `orbital` | `orbital-go` |
| 6 | Tree: state, trust, cache, lock, providers, transactions | `orbital` | `orbital-go` |
| 7 | Engine: the embedding API, name resolution, Treefile | `orbital` | `orbital-go` |
| 8 | CLI, bootstrap, retiring pel-manager, migration from v2 | `ops` binary | none |

Layers 1 and 4 do no I/O. Layer 2 comes after layer 1 because the bootstrap record describes the
signature action, which layer 1 defines.

## Decisions on approach

These are decided.

- **A clean break in formats.** v3 does not read v2 archives, repositories or trees. Packages are
  rebuilt and republished. The last v2 release of `ops` gets an export command that writes a tree's
  state as JSON, which v3 imports, so that no Rust code has to read bbolt.
- **SQLite replaces storm and bbolt everywhere:** tree state, the tree registry, the trust store and
  repository metadata. One schema file is shared by Rust and Go, and vectors include databases
  written by one side and read by the other.
  - **In Rust: [Turso](https://github.com/tursodatabase/turso),** the rewrite of SQLite in Rust,
    provided the files it writes are SQLite files. Its project states file-format compatibility as
    a goal, but I could not confirm from its documentation how complete that is, and reports on its
    maturity differ. So a check comes first, before layer 5, which is the first layer to use a
    database: write files with Turso and read them with SQLite, and the reverse, using the schema
    and the journal mode orbital will use. If the check fails, the fallback is `rusqlite` with
    bundled SQLite.
  - **In Go:** `modernc.org/sqlite`, which needs no cgo.
- **Pkl is evaluated in-process, with no `pkl` binary shipped.**
  - **In Rust:** `pklr`, which opki uses, from
    [our fork](https://github.com/platform-engineering-labs/pklr), which has `pkl:semver`, which
    orbital's Pkl files need (decided 2026-12-21). Orbital pins a commit of the fork's `main`.
    The check and the fork are under layer 3.
  - **In Go:** orbital-go reads `tree.pkl`. It uses `pkl-go` built against the new libpkl, in
    place of running the `pkl` binary as `pkl-go` does today.
- **The Go port follows each layer,** not the whole Rust rewrite. This finds format rules that are
  hard to implement in Go while they are still cheap to change.
- **One crate with features,** as opki does: library `orbital`, binary `ops` behind a `cli` feature,
  and features for S3, HTTPS and DNS so that an embedder compiles only what it uses. In Go, features
  become subpackages.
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
workflow passing.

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

These are scopes, not designs. Each is planned in detail when it starts. "Finishes" lists ideas the
Go code starts and does not complete.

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

Both are pushed. Neither is released: orbital and orbital-go are released when every layer is
done.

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
    ceiling: about 70 records of this size fit, which is some 17 releases on four platforms.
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
- **Left to orbital:**
  - **Layer 5:** that a repository URI ends in `/<publisher>/<reponame>`, matching the publisher
    looked up and the record's `n`.
  - **Layer 8:** the `ver`, `os` and `arch` tags, picking the latest build, and `setup.sh`.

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
    Orbital pins a commit of its `main`.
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
    repository's package of its name, even an older one, unless it is frozen.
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
  - **The `ops://` repository type.** The fetcher and publisher are stubs today.
  - **Refresh** reports every failure as "no metadata" and returns success.
- **Vectors:** metadata files written by each side and read by the other; publish, prune and yank
  sequences; what a given list of channels makes visible.

### Layer 6: tree

- **Scope:** tree state and the tree registry in SQLite, the trust store as opki snapshots, the
  cache, the lock, the providers and the transaction.
- **Design changes:** how a tree stores the metadata of installed packages (change 5). Design input
  needed before this layer is planned.
- **Finishes:**
  - **Transactions.** There is a transaction log and a set of phases, but no journal and no
    rollback, and the `configure` phase and templates are placeholders.
  - **Root mode.** The configuration accepts it and nothing builds a tree for it.
  - **The `offline` security mode.** The schema accepts it and the decoder rejects it. opki's
    offline verifier with a saved trust snapshot provides it.
  - **Revocation.** A placeholder today; opki has it.
- **Transaction ids** are millisecond KSUIDs (change 8). Two transactions in the same second then
  still sort in the order they ran.
  - **To settle here:** which layout. The millisecond variant is not part of the original KSUID
    definition, and libraries that offer one need not agree on the bytes. The layout is written
    into the rules and pinned by vectors, and each side uses a library only if it matches.
- **The trust list** (change 6) is stored here, as records in the tree's database: repository,
  priority, channels, publish URI, prune count, enabled flag. Trust snapshots fetched through opki are stored beside it, filled in
  automatically when a repository is added or refreshed. The Go orbital's `trust.db` and its
  manual import commands have no successor.
  - **Provider switching.** Marked as needed in the provider factory.
  - **Installing files:** written in place, checked afterwards, and symlinks are chowned through.

### Layer 7: engine

- **Scope:** the public embedding API, which replaces `orbital.go`, `options.go` and `mgr`.
- **Design changes:**
  - **Short-name resolution** (change 3). The library returns the candidates it found through the
    trust list. Confirming with the user is a hook the caller supplies, because a library cannot
    prompt.
  - **Treefile** (change 6): a description of a tree that lists the packages to install. Applying
    one creates or updates a tree. It is in the library so that programs embedding orbital-go can
    use it too.
- **Acceptance for orbital-go:** the programs that embed the Go orbital, formae among them, can
  move to it. Today they import `mgr`, `ops`, `opkg`, `opkg/payload`, `platform`, `opm/tree`,
  `opm/records` and `opm/security` from it.
  - **To consider: asking for a package by its metadata.** A request could name a metadata value
    as well as a package, `publisher/packagename/namespace.field=whatever`, to pick out a build
    by something like its commit. This would take the place of semantic versioning's build
    metadata, which versions no longer carry. It needs a text form that cannot be confused with a
    reference or a version, and a rule for what the solver does with it.
  - **Managing the trust list:** add, remove, list and change entries, and initialise a tree with
    the default repositories. A program embedding the library supplies its own defaults, as
    pel-manager and formae do today by passing a configuration.
  - **A Treefile lists repositories, packages, and the os and arch.** Applying one to an empty
    path is enough to build the tree.
  - **`tree.pkl` stays** as the tree's configuration file, holding the platform and the security
    mode. This is configuration and does not go in the database. Its list of repositories is what
    moves out.

### Layer 8: CLI, bootstrap and migration

- **Scope:** the `ops` binary in Rust, packaging it with itself, the release pipeline, and moving
  existing trees and repositories from v2. No Go counterpart.
- **Design changes:** `ops` replaces pel-manager (change 6). What pel-manager does today, and `ops`
  must then do:
  - It is fetched by a shell script as a single binary and runs with no tree and no `pkl` installed.
  - It creates the tree at `/opt/pel` with two repositories built in, and takes a `--channel`,
    an `--install-path` and a `--yes` flag.
  - It installs, updates, removes and lists, with an interactive picker limited to `formae`,
    `orbital` and `pkl`.
  - `formae.sh` runs `pelmgr install formae standard`. A Treefile replaces this.
  - Commands for the trust list replace editing `tree.pkl` and replace the `pki trust` commands.
- **`setup.sh`** (decided 2026-12-21) is one of the release artifacts of `ops`. It:
  1. Fetches the signature records at `ops._sig._opki.<authority>`, with `curl` over
     DNS-over-HTTPS to a resolver that validates DNSSEC, and accepts the answer only when the
     resolver says it validated. It keeps the records for this platform and takes the one with
     the highest version.
  2. Downloads the binary from the record's `u`.
  3. Compares the binary's SHA-512 with the digest in the record, and stops if they differ.
  4. Runs `ops tree init`, asking the user for the path and offering a default.

  What follows from that:
  - **The script checks a digest, not a signature.** A digest in the publisher's DNSSEC-signed
    zone has the same root of trust as a certificate published there. The signature in the
    record is for `ops`, which on its first run checks itself again with full local validation.
  - **This is weaker than what `ops` does:** it trusts the resolver's operator and TLS to it,
    where opki validates the chain itself. `dig` against a public resolver also works but its
    answer can be forged on the network path, and `delv` is not usable everywhere.
  - **Resolvers that answer in JSON and report validation:** Cloudflare and Google, among
    others. To settle when the script is written: ask one and fall back to the other, or ask
    both and require them to agree.
  - **The script is the root of trust,** so it should not be served only from the host the
    binaries come from. Being a release artifact puts it on GitHub, apart from the bucket.
  - **Run as `curl … | bash`,** the script has no terminal on its input, so it asks on
    `/dev/tty`, and takes the path and a "yes" as arguments for unattended use.
- **Finishes:** `tree init --os` and `--arch`, which are declared and never take effect; a `--json`
  output mode.
- **Last step:** archive pelx and pel-manager once the migration is complete.

## Still to decide

- **How orbital-go evaluates Pkl.** Checked on 2026-12-22 against `pkl-go` 0.15.0 and Pkl's
  documentation:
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
      program was built with.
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
  carry it as an indirect dependency. They stay on v2 until layer 7 is done in Go.
- **Two SQLite implementations.** Turso in Rust and a SQLite driver in Go must agree on every file.
  Cross-read vectors are the check. Turso is the younger of the two and is not SQLite's own code.
- **The existing behaviour is untested.** The Go orbital has four unit tests and runs none in CI.
  The vectors for every layer are written from scratch.
