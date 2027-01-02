# Orbital

The Orbital Package System: signed packages, static repositories you can host in any bucket,
and publisher keys distributed through DNS. Its command-line tool is `ops`.

> **Status:** The package manager is stable. Treefiles and templating are still unstable; see
> [Stability](#stability).

```sh
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh
```

```sh
ops install pkl          # install a package and its dependencies
ops list                 # list installed packages
ops update               # update installed packages
```

## Why Orbital

- **Every package is signed and verified before installation.** Packages are namespaced by
  their publisher domain (such as `platform.engineering/pkl`). Signing keys live in that
  domain's DNS under DNSSEC, so there is no keyring to distribute and no central authority to
  trust.
- **Repositories are just static files.** Host a repository in AWS S3, Google Cloud Storage,
  Azure Blob Storage, behind any HTTPS server, or in a local directory. There is no server to
  run.
- **Trees keep installations isolated.** A tree is a self-contained directory where packages
  are installed. Keep one machine-wide tree in `/opt/pel`, one per project, or one per CI job,
  each with its own repositories and packages.
- **Changes are transactional.** Every install, update, and removal is planned, shown before
  applying, executed as a single transaction, and reversible.
- **Trees can be declared.** A Treefile lists a tree's repositories, packages, and settings,
  and `ops apply` converges the tree to match it. The same file works on a laptop, in CI, or
  in a container.
- **It is a library first.** Everything `ops` does is available to embed in Rust and in
  [Go](https://github.com/platform-engineering-labs/orbital-go), with identical behavior and
  file formats.

## Stability

Orbital has two parts at different maturity stages, and each release notes which part it
touches.

**The package manager is stable.** These interfaces will not make breaking changes:

- package management: installing, updating, removing, freezing, verifying, and repairing;
- transactions and transaction history;
- trees and the tree database (newer versions of `ops` migrate existing databases in place);
- repositories (in cloud buckets, over HTTPS, or in local directories) and channels;
- signing and DNS-based publisher trust;
- building and publishing packages (the `.opkg` archive format and `Opkgfile`);
- the setup script, plus the CLI commands, output, and error codes for everything above.

**Treefiles and templating are unstable.** They may change without backwards compatibility
while container image support is developed:

- Treefiles: schema, `ops apply` and `ops plan apply`, properties, and recorded intent
  (`ops intent`);
- configuration and templates: the `config` block, `ops cfg`, `.otpl` templates and the
  `Template` action, `ops configure`, and `@Runtime` properties;
- [setup-orbital](https://github.com/platform-engineering-labs/setup-orbital), which sets up a
  tree from a Treefile in CI.

A tree created from a Treefile is still an ordinary tree, so its packages can always be
managed with the stable commands. Breaking changes to unstable features are called out in the
[changelog](Changelog.md). Planned work is tracked in the [roadmap](Roadmap.md).

**The libraries** are still 0.x: the Rust and Go library APIs may change between minor
versions across both parts.

## Install

```sh
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh
```

The script looks up the latest `ops` release for your platform in the publisher's DNS,
downloads it, verifies its SHA-512 digest against the DNS record, and creates a tree with
`ops` installed in it. It prompts for the tree path (defaulting to `/opt/pel`, using `sudo`
if needed) and prints the line to add to your shell profile so the tree's `bin` directory is
on your `PATH`.

To choose a path or run unattended:

```sh
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh -s -- --path ~/tools --yes
```

To install a specific version instead of the latest, pass it the same way `ops install` does:

```sh
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh -s -- --yes orbital@0.21.0
```

Run the script with `--help` for all options. Orbital supports Linux (`x86-64` and `arm64`)
and macOS (`arm64`).

If the target path already contains a tree created by Orbital 0.2, the script offers to
upgrade it in place: installed packages are preserved and updated where newer builds exist,
and the previous state is backed up to `.ops-v2` inside the tree. `ops tree upgrade` does the
same for an existing tree.

## Using `ops`

### Packages

```sh
ops install pkl opki             # by name
ops install pkl@0.33.2           # specific version
ops install ./tool.opkg          # local file or URL
ops status pkl                   # available versions and installed version
ops info pkl                     # package details
ops update                       # update everything, or specific packages
ops remove pkl
ops freeze pkl                   # pin a package at its current version; ops thaw unpins it
```

Before making changes, `ops` shows the plan and asks for confirmation. Use `ops plan install pkl`
to preview without prompting, or pass `--yes` to skip confirmation.

### Transactions

```sh
ops transaction list
ops transaction show <id>
ops transaction reverse <id>     # undo a previous transaction
```

### Trees

By default, `ops` operates on the tree it is installed in. Target another tree with
`--tree PATH` or the `OPS_TREE` environment variable.

```sh
ops tree init work ~/work-tree   # create a ready-to-use tree and register it by name
ops tree list
ops tree switch work             # make it the active tree on your PATH
```

`ops tree init` creates a ready-to-use tree configured with the `platform.engineering/pel`
repository (on the `stable` channel) and installs the `orbital` package (`ops`) into it. That
requires network access; if any step fails, nothing is left behind. To create an offline tree
with no repositories or packages, pass `--empty`:

```sh
ops tree init bare ~/bare-tree --empty
```

When you create a tree for a different platform using `--os` and `--arch`, it installs that
platform's `ops` binary, which the host machine can't run. For that reason it is registered
without becoming the active tree (whether or not `--empty` is passed); run
`ops tree switch NAME` if you want to switch to it anyway.

### Repositories

A tree installs packages from its configured repositories and the channels it subscribes to.

```sh
ops repo add platform.engineering/pel --channel stable
ops repo list
ops repo contents                # list packages in a repository
ops refresh                      # fetch the latest package metadata
```

`platform.engineering/pel` is a short repository name (`publisher/name`). Orbital resolves its
URL from the publisher's DNSSEC-validated DNS records on each use, so trees automatically
follow if a publisher moves its repository. You can also add a repository by explicit URL
(used as given, without DNS lookup) when a publisher doesn't publish DNS records for it:
`ops repo add https://packages.example.com/repos/example.com/main --channel stable`.

### Treefiles

> **Unstable:** Treefiles may change while container image support is developed. See
> [Stability](#stability).

A Treefile declares a tree's desired state. `ops apply` creates the tree if needed, configures
its repositories, and installs or removes packages until the tree matches the file.

```pkl
amends "orbital:/treefile.pkl"

repositories {
  new {
    name = "platform.engineering/pel"   // or address = "https://.../platform.engineering/pel"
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

The applied Treefile is saved as the tree's **intent**, so running `ops --tree ./tools apply`
with no file reapplies that same state. Additional Treefiles can be layered on top without
removing existing entries:

```sh
ops --tree ./tools apply --layer Extra        # merge Extra on top of existing intent
ops --tree ./tools intent show                # print the combined intent as a single Treefile
ops --tree ./tools intent clear               # clear recorded intent without changing the tree
```

A Treefile can also declare properties, which automatically become CLI flags for `ops apply`
(see `ops apply --help`). The tree remembers the values you pass, so running
`ops apply --name value` later re-evaluates the recorded Treefiles with the updated value.

The setup script also accepts a Treefile to bootstrap a machine in one step. Combine it with
`--layer` to overlay your own Treefile on an existing tree repeatedly:

```sh
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh -s -- --path ./tools --treefile Treefile --yes
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh -s -- --treefile Mine --layer --yes
```

Anything after `--` is forwarded directly to `ops apply` for Treefile properties:

```sh
curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh -s -- --treefile Mine --yes -- --channel beta
```

### Configuring

> **Unstable:** Templates and `ops configure` may change while container image support is
> developed. See [Stability](#stability).

Packages can include `.otpl` template files using embedded Pkl between `<%` and `%>`:

```
listen <%= cfg.app.port %>;
workers <%= sys.cores_usable %>;
<% for (host in cfg.app.hostnames) { %>
server_name <%= host %>;
<% } %>
```

`ops apply` installs package files into the tree; `ops configure` renders their templates
using the tree's settings (`cfg`), package metadata (`pkg`), tree metadata (`tree`), and host
facts (`sys`):

```sh
ops cfg set app.port 8443          # or set it in the Treefile's config block
ops plan configure                 # preview what would be written
ops configure                      # render and write template outputs
ops apply Treefile --configure     # apply and configure in one step
```

Configuring never touches repositories or the network, so a tree can be assembled on one
machine and configured on another. Run `ops cfg show sys` to see the host facts exposed to
templates.

Treefile properties marked `@Runtime` can be passed to `ops configure`, updating only
settings and rendered templates:

```sh
ops configure --port 9000
```

A Treefile can also define its own templates to override a package's templates or add new ones
(see the `templates` block in `schema/treefile.pkl`).

## GitHub Actions

[setup-orbital](https://github.com/platform-engineering-labs/setup-orbital) creates a tree from
a Treefile and adds its `bin` directory to `PATH` for the rest of the job:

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

A package is defined by an `Opkgfile` and built from a staging directory laid out as it should
appear in the tree:

```pkl
amends "orbital:/opkg.pkl"

import "pkl:semver"

name = "tool"
version = semver.Version(read("env:VERSION"))
publisher = "example.com"
license = "Apache-2.0"
summary = "tool - what it does in one line"
description = "A longer description"
```

```sh
# dist/bin/tool becomes bin/tool in the tree
VERSION=1.2.3 ops opkg build Opkgfile --sign
ops opkg verify tool@1.2.3_*.opkg       # verify integrity and publisher signature
```

Signing uses your publisher key, imported once with `ops keypair import CERTIFICATE KEY`.
Create keys and publish their verification certificates to your domain's DNS with
[opki](https://github.com/platform-engineering-labs/opki).

Initialize a repository once, then publish packages to it:

```sh
ops repo init s3://my-bucket/repos/example.com/main
ops repo add https://my-bucket.example.com/repos/example.com/main \
    --publish s3://my-bucket/repos/example.com/main --channel stable
ops publish tool@1.2.3_*.opkg --channel stable
```

Channels let you publish a build to `dev` first and promote it to `stable` later with
`ops channel add`. `ops yank` permanently withdraws a build from all channels.

## Embedding Orbital

The library exposes everything `ops` does. Trees open read-only by default, and every change
produces a proposal you can inspect before applying.

```rust
use orbital::engine::{InstallTarget, Orbital};

// open a tree read-only
let orbital = Orbital::at("/opt/pel").open()?;
for package in orbital.installed()? {
    println!("{}", package.id());
}

// refresh, plan, inspect, and apply changes
let mut orbital = Orbital::at("/opt/pel").writable().switch_user().open()?;
orbital.refresh()?;
let targets: Vec<InstallTarget> = vec!["platform.engineering/pkl".parse()?];
let proposal = orbital.propose_install(&targets)?;
for operation in proposal.operations() {
    println!("{} {}", operation.change.as_str(), operation.package);
}
orbital.apply(&proposal)?;
```

For applications that manage their own installation (self-updates or plugin management), the
engine answers those questions directly without manual version arithmetic:

```rust
use orbital::engine::{Orbital, Query};

let orbital = Orbital::of_program().open()?;      // the tree this binary is installed in

// find which package owns this binary and check for a newer release
if let Some(me) = orbital.own_package()? {
    let releases = orbital.releases(&me.clone().into())?;
    if let Some(newer) = releases.update() {
        println!("{} is available", newer.version());
    }
}

// query installed packages by header metadata
let plugins = Query::new().metadata("display", "kind", &["plugin"]);
for package in orbital.installed_matching(&plugins)? {
    println!("{}", package.id());
}
```

A program can also supply the repositories for a single open. They replace the tree's stored
repository list for that open only: the stored list is neither read nor modified, whether the
tree is opened read-only or writable. Refresh, search, install, update, fetch, and publish all
use the supplied repositories, and a per-open `channels` override still applies on top.

```rust
use orbital::engine::{NamedRepository, Orbital};
use orbital::tree::TrustEntry;

let mut orbital = Orbital::at("/opt/pel")
    .writable()
    // by address
    .repositories(vec![TrustEntry::new(
        "https://repo.example/a.example/main".parse()?,
        ["stable".parse()?].into(),
    )])
    // by short name, resolved through the publisher's DNS records
    .named_repositories(vec![NamedRepository::new(
        "platform.engineering/pel".parse()?,
        ["stable".parse()?].into(),
    )])
    .open()?;
orbital.refresh()?;
```

Only cache is kept for such repositories, under the tree's `cache` directory and keyed by
`publisher/name`: the refreshed metadata, and the address each repository was last reached at
(which is how a short-named repository is found on a later `offline` run). A later read-only
open that supplies the same repositories sees the cached metadata without refreshing. An
empty list means no repositories at all. Opening a tree with a Treefile and these is an
`invalid-request` error.

This is the one way for a program to say its repositories for a run; opening a tree never
rewrites its stored list. `initial_repositories(entries)` only sets the stored list a new
tree starts with when `init` creates it, and passing it to `open` on an existing tree is an
`invalid-request` error.

Updates never downgrade a package; to roll back to an older version, install that version
explicitly. After applying a proposal, `applied.changes()` reports the previous and new
version for every affected package.

```toml
[dependencies]
orbital = { git = "https://github.com/platform-engineering-labs/orbitalv3", tag = "v0.21.0", features = ["dns"] }
```

Building requires a C compiler and CMake (for the cryptography dependency).

Cargo features control what gets compiled. Everything is enabled by default except `s3`,
`gcs`, `azure`, and `dns`. With `--no-default-features`, the crate provides only the core data
model with no I/O.

| Feature | Adds |
|---|---|
| `archive` | Reading, building, and signing `.opkg` archives |
| `pkl` | In-process Pkl evaluation for Opkgfiles, Treefiles, and templates (no `pkl` binary required) |
| `solve` | Dependency resolution |
| `repository` | Local directory repositories: metadata, channels, fetch, and publish |
| `https` | Reading repositories over HTTPS |
| `s3` | AWS S3 repositories (`s3://`). Off by default; pulls in the AWS SDK |
| `gcs` | Google Cloud Storage repositories (`gs://`). Off by default; pulls in the GCS client |
| `azure` | Azure Blob Storage repositories (`az://account/container`). Off by default; pulls in the Azure SDK |
| `tree` | Trees: installed state, trust, cache, and transactions |
| `engine` | The high-level embedding API shown above |
| `dns` | DNSSEC publisher lookup. Off by default; pulls in the DNS resolver |

Repositories store objects through [ostore](https://github.com/platform-engineering-labs/ostore),
which is re-exported as `orbital::ostore`. Storage backend semantics are documented in
`ostore`'s `Design.md`, while [Design.md](Design.md) here specifies how Orbital uses them.

Callers can also plug in custom implementations for external I/O (publisher trust lookup,
repository backends, and archive fetching) while keeping the defaults for everything else; see
the `orbital::engine` docs for details.

The Go library, [orbital-go](https://github.com/platform-engineering-labs/orbital-go), provides
the same API in idiomatic Go. Starting with `v0.14.0`, both libraries share version numbers,
behavior, and test vectors. Programs that embed `orbital-go` without evaluating Pkl files or
importing cloud store backends compile as pure Go (`CGO_ENABLED=0`) with no cgo, no Pkl, and
no cloud SDKs.

## How it works

- **Names.** Packages are named `publisher/name`, so two publishers can use the same package
  name without colliding. When a short name is unambiguous, `ops` accepts it.
- **Versions.** Every build version combines a semantic version with a UTC build timestamp,
  such as `1.2.3_20261221T093000Z`. Requesting `1.2.3` matches any build of that release.
- **Archives.** Each package is a single `.opkg` file containing a manifest and compressed file
  payloads. Every byte is accounted for in the manifest, and every file's size and digest are
  checked on read.
- **Signatures.** Packages carry two publisher signatures: one over the header and one over the
  full manifest, verified against certificates published in the publisher's DNS.
- **Repositories.** Each repository holds a per-platform SQLite metadata database alongside the
  `.opkg` archives. Metadata entries are verified on refresh; any entry with an invalid
  signature is ignored and never offered for installation.

[Design.md](Design.md) is the full specification shared by the Rust and Go implementations.
[docs/Plan.md](docs/Plan.md) holds the working plan and open items, and
[Changelog.md](Changelog.md) lists changes by release.

Orbital builds on [osat](https://github.com/platform-engineering-labs/osat) for dependency
resolution and [opki](https://github.com/platform-engineering-labs/opki) for signing and
verification. It is a ground-up rewrite of the
[original Orbital](https://github.com/platform-engineering-labs/orbital) and does not use its
tree or repository formats directly (though `ops tree upgrade` and the setup script can upgrade
Orbital 0.2 trees in place).

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo clippy -p ops --all-targets -- -D warnings
cargo test
cargo test -p ops
cargo test --no-default-features
```

The test vectors in [testdata/vectors](testdata/vectors) are generated directly from the test
cases. After changing a case, regenerate them and copy the updated files into `orbital-go`
(whose interop workflow fails if the two copies diverge):

```sh
cargo test -- --ignored regenerate_vectors
```

## License

Apache-2.0. See [LICENSE](LICENSE).
