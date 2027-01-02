# Orbital

The Orbital Package System: signed packages, repositories you can host in a bucket, and publisher
keys distributed through DNS. Its command line is `ops`.

> **Status:** the package manager is stable. Treefiles, and what is built on them, are not yet:
> see [Stability](#stability).

```sh
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh
```

```sh
ops install pkl          # install a package and what it depends on
ops list                 # what is installed
ops update               # bring everything up to date
```

## Why Orbital

- **Every package is signed, and the signature is checked before anything is installed.** A
  package is named with its publisher, `platform.engineering/pkl`, and the publisher is a domain.
  Its keys are published in that domain's DNS, protected by DNSSEC, so there is no keyring to
  distribute and no central authority to trust.
- **A repository is just files.** Host one in an S3 or Google Cloud Storage bucket, behind any
  HTTPS server, or in a directory. There is no server to run.
- **Trees keep installations apart.** A tree is a directory that packages are installed into. Have
  one for the machine in `/opt/pel`, one per project, or one per CI job, each with its own
  repositories and packages.
- **Changes are transactions.** Every install, removal and update is planned, shown, applied as a
  whole, and can be reversed.
- **A tree can be declared.** A Treefile lists a tree's repositories and packages, and
  `ops apply` makes the tree match it. The same file sets up a laptop, a build machine and a
  container.
- **It is a library too.** Everything `ops` does is available to embed, in Rust and in
  [Go](https://github.com/platform-engineering-labs/orbital-go), with the same behaviour and the
  same file formats.

## Stability

Orbital is two things at different stages, and a release says which one it changes.

**The package manager is stable.** These will not change in a way that breaks what depends on
them:

- packages: installing, updating, removing, freezing, verifying and repairing them;
- transactions and their history;
- trees, and the tree database, which a newer `ops` upgrades in place;
- repositories, in a bucket, behind HTTPS or in a directory, and their channels;
- signing, and trust in a publisher through DNS;
- building and publishing packages: the `.opkg` archive and the Opkgfile;
- the setup script, and the commands, output and error codes of `ops` for all of the above.

**Treefiles, and what is built on them, are unstable.** They will change, without a period in
which both ways work, while container images are added to Orbital:

- the Treefile: its schema, `ops apply` and `ops plan apply`, properties and what a tree remembers
  of what it was applied with (`ops intent`);
- what a tree is told and how it is configured: the `config` block, `ops cfg`, templates
  (`.otpl` files and the `Template` action), `ops configure`, and properties given when a tree is
  configured;
- [setup-orbital](https://github.com/platform-engineering-labs/setup-orbital), which creates a
  tree from a Treefile.

A tree made from a Treefile is an ordinary tree, and its packages are managed by the stable
commands whatever happens to Treefiles. Where a release changes something unstable, the
[changelog](Changelog.md) says so. Where Orbital is going, and what is not built yet, is in the
[roadmap](Roadmap.md).

**The library** is 0.x: its API may change between minor versions, in either part.

## Install

```sh
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh
```

The script finds the newest `ops` for your machine in the publisher's DNS, downloads it, checks
its SHA-512 against the published record, and creates a tree with `ops` installed in it. It asks
where to create the tree and defaults to `/opt/pel`, using `sudo` if that location is not
writable. It then prints the line to add to your shell profile so the tree's programs are on your
`PATH`.

To choose the location, or run it unattended:

```sh
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh -s -- --path ~/tools --yes
```

It installs the newest `ops`. To install a version of it, name it as `ops install` would:

```sh
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh -s -- --yes orbital@0.20.0
```

Run it with `--help` for every option. Orbital runs on Linux (x86-64 and arm64) and macOS (arm64).

If the location already holds a tree made by Orbital 0.2, the script offers to upgrade it in
place: every installed package is kept and updated where a newer one is published, and what the
old version stored is left in `.ops-v2` inside the tree. `ops tree upgrade` does the same for a
tree you name.

## Using ops

### Packages

```sh
ops install pkl opki             # by name
ops install pkl@0.33.2           # a specific version
ops install ./tool.opkg          # from a file, or a URL
ops status pkl                   # the versions available, and which is installed
ops info pkl                     # details of a package
ops update                       # update everything, or name packages
ops remove pkl
ops freeze pkl                   # hold a package at its version; ops thaw releases it
```

Before it changes anything, `ops` shows what it will do and asks. `ops plan install pkl` shows
the plan without the option to apply it, and `--yes` skips the question.

### Transactions

```sh
ops transaction list
ops transaction show <id>
ops transaction reverse <id>     # undo what a transaction did
```

### Trees

`ops` acts on the tree it is installed in. Name another with `--tree PATH` or the `OPS_TREE`
environment variable.

```sh
ops tree init work ~/work-tree   # create a tree that is ready to use, and register it under a name
ops tree list
ops tree switch work             # make it the current tree: its bin directory is on your PATH
```

`ops tree init` makes a tree that is ready to use: it has the repository
`platform.engineering/pel`, on the channel `stable`, and the `orbital` package, which is `ops`
itself, installed from it. That needs the network, and if any of it fails no tree is made. To
make a tree with no repository and no package, which reaches nothing, say `--empty`:

```sh
ops tree init bare ~/bare-tree --empty
```

A tree made for another platform, with `--os` and `--arch`, gets that platform's `ops`, which
this machine cannot run. So it is registered and is not made the current tree, with or without
`--empty`: `ops tree switch NAME` makes it current if that is what you want.

### Repositories

A tree installs from the repositories it has been given, and from the channels of each that it
subscribes to.

```sh
ops repo add platform.engineering/pel --channel stable
ops repo list
ops repo contents                # the packages a repository has
ops refresh                      # fetch the latest package metadata
```

`platform.engineering/pel` is the repository's short name, `publisher/name`. Where the repository
is comes from the publisher's DNS records, validated with DNSSEC, and is looked up again each
time the tree uses it, so that a tree follows a repository its publisher moves. A repository can
still be added by its address, which is then used as given and never looked up, and is what to
use for a repository whose publisher has no record of it:
`ops repo add https://packages.example.com/repos/example.com/main --channel stable`.

### Treefiles

> **Unstable:** Treefiles will change while container images are added. See
> [Stability](#stability).

A Treefile says everything a tree is. `ops apply` creates the tree if it does not exist, sets its
repositories, and installs and removes packages until the tree holds exactly what is listed.

```pkl
amends "orbital:/treefile.pkl"

repositories {
  new {
    name = "platform.engineering/pel"   // or address = "https://…/platform.engineering/pel"
    channels { "stable" }
  }
}

packages {
  "platform.engineering/orbital"
  "platform.engineering/pkl@0.33.2"
}
```

```sh
ops --tree ./tools apply Treefile
```

What the Treefile says is recorded as the tree's **intent**, so `ops --tree ./tools apply` alone
makes the tree exactly that again. More can be laid over it, and nothing is removed:

```sh
ops --tree ./tools apply --layer Extra        # add what Extra says, and replace what both say
ops --tree ./tools intent show                # the intent, as one Treefile
ops --tree ./tools intent clear               # forget it: the tree itself is left as it is
```

A Treefile can also declare properties, which become options of `ops apply`: see
`ops apply --help`. The tree remembers what they were given, and `ops apply --name value` with
no Treefile evaluates the tree's Treefiles again with the new value.

The setup script takes one too, to bootstrap a machine in a single step. With `--layer` the
Treefile is laid over what the tree has, so an installer of your own can wrap the script and
be run again and again:

```sh
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh -s -- --path ./tools --treefile Treefile --yes
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh -s -- --treefile Mine --layer --yes
```

What follows a `--` is given to `ops apply` as it is, for the Treefile's properties:

```sh
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh -s -- --treefile Mine --yes -- --channel beta
```

### Configuring

> **Unstable:** templates and configuring will change while container images are added. See
> [Stability](#stability).

A package can carry templates: files named `.otpl`, with Pkl between `<%` and `%>`.

```
listen <%= cfg.app.port %>;
workers <%= sys.cores_usable %>;
<% for (host in cfg.app.hostnames) { %>
server_name <%= host %>;
<% } %>
```

`ops apply` puts a package's files in the tree. `ops configure` then writes what its templates
produce, from what the tree was told (`cfg`), the package (`pkg`), the tree (`tree`) and the
machine (`sys`):

```sh
ops cfg set app.port 8443          # or say it in the Treefile's config block
ops plan configure                 # what would be written
ops configure                      # write it
ops apply Treefile --configure     # both, in one step
```

Configuring reads no repository and needs no network, so a tree can be built on one machine and
configured on another. `ops cfg show sys` shows what a template sees of the machine.

A Treefile property marked `@Runtime` can be given when configuring, and changes only the tree's
settings and templates:

```sh
ops configure --port 9000
```

A Treefile can also carry templates of its own, to replace a package's or add to them: see the
`templates` block in `schema/treefile.pkl`.

## GitHub Actions

[setup-orbital](https://github.com/platform-engineering-labs/setup-orbital) creates a tree from a
Treefile and puts its programs on `PATH` for the rest of the job:

```yaml
- uses: platform-engineering-labs/setup-orbital@v0
  with:
    treefile: |
      repositories {
        new {
          name = "platform.engineering/pel"
          channels { "stable" }
        }
      }

      packages {
        "platform.engineering/pkl"
      }

- run: pkl --version
```

## Publishing packages

A package is described by an Opkgfile and built from a directory laid out as it will be installed:

```pkl
amends "orbital:/opkg.pkl"

import "pkl:semver"

name = "tool"
version = semver.Version(read("env:VERSION"))
publisher = "example.com"
license = "Apache-2.0"
summary = "tool - what it does in a line"
description = "A longer description"
```

```sh
# dist/bin/tool becomes bin/tool in the tree
VERSION=1.2.3 ops opkg build Opkgfile --sign
ops opkg verify tool@1.2.3_*.opkg       # intact, and signed by its publisher
```

Signing uses your publisher's key, imported once with `ops keypair import CERTIFICATE KEY`. The
certificates that let others verify it are published in your domain's DNS with
[opki](https://github.com/platform-engineering-labs/opki), which also creates the keys.

A repository is created once, then published to:

```sh
ops repo init s3://my-bucket/repos/example.com/main
ops repo add https://my-bucket.example.com/repos/example.com/main \
    --publish s3://my-bucket/repos/example.com/main --channel stable
ops publish tool@1.2.3_*.opkg --channel stable
```

Channels let a package be published to `dev` first and added to `stable` later, with
`ops channel add`. `ops yank` withdraws a package for good.

## Embedding Orbital

The library does everything the command line does. A tree is opened to read unless asked
otherwise, and every change is a proposal that can be inspected before it is applied.

```rust
use orbital::engine::{InstallTarget, Orbital};

// read a tree
let orbital = Orbital::at("/opt/pel").open()?;
for package in orbital.installed()? {
    println!("{}", package.id());
}

// change one: refreshed, proposed, shown, and then applied
let mut orbital = Orbital::at("/opt/pel").writable().switch_user().open()?;
orbital.refresh()?;
let targets: Vec<InstallTarget> = vec!["platform.engineering/pkl".parse()?];
let proposal = orbital.propose_install(&targets)?;
for operation in proposal.operations() {
    println!("{} {}", operation.change.as_str(), operation.package);
}
orbital.apply(&proposal)?;
```

For a program that manages its own installation, such as one that updates itself or installs
its own plugins, the engine answers the questions directly, so the program needs no version
arithmetic and no knowledge of builds:

```rust
let orbital = Orbital::of_program().open()?;      // the tree this program is installed in

// which package am I, and is there a newer release of me?
if let Some(me) = orbital.own_package()? {
    let releases = orbital.releases(&me.clone().into())?;
    if let Some(newer) = releases.update() {
        println!("{} is available", newer.version());
    }
}

// packages by what their headers say they are
let plugins = Query::new().metadata("display", "kind", &["plugin"]);
for package in orbital.installed_matching(&plugins)? {
    println!("{}", package.id());
}
```

An update never moves a package to an older version; to go back, install the version by name.
After any change, `applied.changes()` says what happened to each package: the version it had and
the version it has.

```toml
[dependencies]
orbital = { git = "https://github.com/platform-engineering-labs/orbitalv3", tag = "v0.20.0", features = ["dns"] }
```

The Go library, [orbital-go](https://github.com/platform-engineering-labs/orbital-go), has the
same version: from v0.14.0 the two are released together, and one number is the same behaviour
in both, held to the same test vectors.

Building needs a C compiler and CMake, for the cryptography library.

Features choose what is compiled. All are on by default except `s3`, `gcs`, `azure` and `dns`.
With none, the crate is the data model alone and does no I/O.

| Feature | Adds |
|---|---|
| `archive` | Reading, building and signing `.opkg` archives |
| `pkl` | Opkgfiles, evaluated in process: no `pkl` has to be installed |
| `solve` | Dependency resolution |
| `repository` | Repositories in a directory: metadata, channels, fetch and publish |
| `https` | Reading a repository over HTTPS |
| `s3` | A repository in an S3 bucket. Off by default: it brings the AWS client |
| `gcs` | A repository in a Google Cloud Storage bucket (`gs://`). Off by default: it brings Google's client |
| `azure` | A repository in an Azure Blob Storage container (`az://account/container`). Off by default: it brings Microsoft's client |
| `tree` | Trees: what is installed, trust, the cache, transactions |
| `engine` | The embedding API shown above |
| `dns` | Looking publishers up in DNS. Off by default: it brings a resolver |

What a repository is kept in is a store of [ostore](https://github.com/platform-engineering-labs/ostore),
which `orbital::ostore` re-exports: how a directory, a server and each kind of bucket behave is in
its Design.md, and `Design.md` here says what a repository does with one.

A program can supply its own way of reaching the outside world (how a publisher's keys are looked
up, where repositories are stored, how a file is fetched) and keep the standard ones for the
rest. `orbital::engine` documents this.

The Go library, [orbital-go](https://github.com/platform-engineering-labs/orbital-go), has the
same API in Go's shape. Both are held to the same rules and the same test vectors. A Go program
that gives its tree's configuration as a value builds as pure Go, with no cgo and no Pkl.

## How it works

- **Names.** A package is `publisher/name`. Two publishers can each have a package of the same
  name; where a short name is unambiguous, `ops` accepts it.
- **Versions.** A version is a semantic version plus the time it was built,
  `1.2.3_20261221T093000Z`. Asking for `1.2.3` matches any build of that release.
- **Archives.** A package is one `.opkg` file: a manifest and the compressed contents of each
  file. The manifest accounts for every byte, and every file is checked against its size and
  digest when it is read.
- **Signatures.** A package carries two signatures from its publisher, one over its header and
  one over the whole manifest. They are verified against certificates the publisher's domain
  publishes in DNS.
- **Repositories.** A repository is a metadata database per platform, plus the archives. Metadata
  is itself verified: an entry whose signature does not check out is never offered for install.

[Design.md](Design.md) is the full specification, written tightly enough that the Rust and Go
implementations behave the same. [docs/Plan.md](docs/Plan.md) records how the work is organised
and what is left, and [Changelog.md](Changelog.md) what each release changed.

Orbital builds on [osat](https://github.com/platform-engineering-labs/osat) for dependency
resolution and [opki](https://github.com/platform-engineering-labs/opki) for signing and
verification. It is a rewrite of the
[original Orbital](https://github.com/platform-engineering-labs/orbital), and does not read that
version's trees or repositories.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo clippy -p ops --all-targets -- -D warnings
cargo test
cargo test -p ops
cargo test --no-default-features
```

The test vectors in [testdata/vectors](testdata/vectors) are generated from the same cases the
tests run. After changing a case, regenerate them and copy them to orbital-go, whose interop
workflow fails until the two copies match:

```sh
cargo test -- --ignored regenerate_vectors
```

## License

Apache-2.0. See [LICENSE](LICENSE).
